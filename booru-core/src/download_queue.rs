use std::{
    collections::{HashSet, VecDeque},
    num::NonZeroUsize,
    sync::{Arc, Mutex},
    time::Duration,
};

use tokio::{sync::watch, task::AbortHandle, time::Instant};

use crate::{
    DownloadClock, DownloadControl, DownloadDestination, DownloadError, DownloadOptions,
    DownloadPlanError, DownloadQuality, DownloadedPost, OriginalError, OriginalSource, Post,
    PostId, Privacy, QueueDownloadStore, SavedFile, Tag, TransportKind, download::finish_download,
};

/// Stable within the queue that issued it.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub struct JobId(usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchEnqueue {
    Added,
    Active,
    Unavailable,
}

#[derive(Debug, Clone)]
pub enum DownloadState {
    Queued,
    Running,
    Cancelling,
    WaitingRetry { delay: Duration },
    Cancelled,
    Failed(Arc<DownloadError>),
    Succeeded,
}

impl DownloadState {
    pub fn active(&self) -> bool {
        !matches!(self, Self::Cancelled | Self::Failed(_) | Self::Succeeded)
    }
}

#[derive(Debug, Clone)]
pub struct DownloadJob {
    pub id: JobId,
    pub post: PostId,
    pub state: DownloadState,
    pub failed_at: Option<std::time::SystemTime>,
    /// Transfer attempts started in this run. An explicit transfer retry starts a new run.
    pub attempt: u8,
    pub bytes_written: u64,
    pub total_bytes: Option<u64>,
    pub quality: DownloadQuality,
    pub destination: Option<DownloadDestination>,
    /// Retained across metadata-only retries.
    pub saved_file: Option<SavedFile>,
    pub can_add_to_library: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelResult {
    Requested,
    TooLate,
    UnknownJob,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RetryError {
    #[error("unknown download job")]
    UnknownJob,
    #[error("only a cancelled or failed job can be retried")]
    InvalidState,
    #[error("another job for this post is already active")]
    PostActive(JobId),
}

struct PendingPlan {
    options: DownloadOptions,
    query: Option<Vec<Tag>>,
    clock: DownloadClock,
}

struct Entry {
    store: Arc<dyn QueueDownloadStore>,
    post: Arc<Post>,
    job: DownloadJob,
    control: Option<DownloadControl>,
    timer: Option<AbortHandle>,
    pending_plan: Option<PendingPlan>,
    prepared_store: Option<Arc<dyn QueueDownloadStore>>,
    privacy: Privacy,
}

struct Jobs {
    entries: Vec<Entry>,
    ready: VecDeque<JobId>,
    running: usize,
    view: watch::Sender<Vec<DownloadJob>>,
}

impl Jobs {
    fn publish(&self, id: JobId) {
        self.view
            .send_modify(|jobs| jobs[id.0] = self.entries[id.0].job.clone());
    }

    fn active_job(&self, post: &PostId, privacy: Privacy) -> Option<JobId> {
        self.entries
            .iter()
            .rev()
            .find(|e| e.privacy == privacy && e.job.post == *post && e.job.state.active())
            .map(|e| e.job.id)
    }

    fn push(
        &mut self,
        post: Post,
        store: Arc<dyn QueueDownloadStore>,
        pending_plan: Option<PendingPlan>,
        privacy: Privacy,
    ) -> Result<JobId, DownloadPlanError> {
        let quality = match &pending_plan {
            Some(plan) => plan.options.rendition(&post)?.0,
            None => DownloadQuality::Original,
        };
        let id = JobId(self.entries.len());
        self.entries.push(Entry {
            store,
            job: DownloadJob {
                id,
                post: post.id.clone(),
                state: DownloadState::Queued,
                failed_at: None,
                attempt: 0,
                bytes_written: 0,
                total_bytes: None,
                quality,
                destination: None,
                saved_file: None,
                can_add_to_library: false,
            },
            post: Arc::new(post),
            control: None,
            timer: None,
            pending_plan,
            prepared_store: None,
            privacy,
        });
        self.ready.push_back(id);
        Ok(id)
    }

    fn cancel(&mut self, id: JobId) -> CancelResult {
        let Some(entry) = self.entries.get_mut(id.0) else {
            return CancelResult::UnknownJob;
        };
        match entry.job.state {
            DownloadState::Queued => self.ready.retain(|queued| *queued != id),
            DownloadState::WaitingRetry { .. } => {
                if let Some(timer) = entry.timer.take() {
                    timer.abort();
                }
            }
            DownloadState::Running => {
                if !entry.control.as_ref().unwrap().cancel() {
                    return CancelResult::TooLate;
                }
                entry.job.state = DownloadState::Cancelling;
                self.publish(id);
                return CancelResult::Requested;
            }
            DownloadState::Cancelling | DownloadState::Cancelled => return CancelResult::Requested,
            DownloadState::Succeeded | DownloadState::Failed(_) => return CancelResult::TooLate,
        }
        entry.job.state = DownloadState::Cancelled;
        self.publish(id);
        CancelResult::Requested
    }
}

struct Queue {
    source: Arc<dyn OriginalSource>,
    store: Arc<dyn QueueDownloadStore>,
    limit: NonZeroUsize,
    jobs: Mutex<Jobs>,
}

/// In-memory FIFO queue for posts selected from search results. Submit work on a Tokio runtime.
pub struct DownloadQueue {
    inner: Arc<Queue>,
}

impl DownloadQueue {
    pub fn new(source: Arc<dyn OriginalSource>, store: Arc<dyn QueueDownloadStore>) -> Self {
        Self::with_limit(source, store, NonZeroUsize::new(2).unwrap())
    }

    pub fn with_limit(
        source: Arc<dyn OriginalSource>,
        store: Arc<dyn QueueDownloadStore>,
        limit: NonZeroUsize,
    ) -> Self {
        Self {
            inner: Arc::new(Queue {
                source,
                store,
                limit,
                jobs: Mutex::new(Jobs {
                    entries: Vec::new(),
                    ready: VecDeque::new(),
                    running: 0,
                    view: watch::Sender::new(Vec::new()),
                }),
            }),
        }
    }

    /// The latest snapshot in submission order. Release borrowed views before queue calls or awaits.
    pub fn subscribe(&self) -> watch::Receiver<Vec<DownloadJob>> {
        self.inner.jobs.lock().unwrap().view.subscribe()
    }

    pub fn enqueue(&self, post: Post) -> JobId {
        self.enqueue_to(post, self.inner.store.clone(), Privacy::Normal)
    }

    pub(crate) fn enqueue_to(
        &self,
        post: Post,
        store: Arc<dyn QueueDownloadStore>,
        privacy: Privacy,
    ) -> JobId {
        self.enqueue_with(post, store, None, privacy)
            .expect("legacy submission is infallible")
    }

    pub fn enqueue_planned(
        &self,
        post: Post,
        options: DownloadOptions,
        query: Option<Vec<Tag>>,
        clock: DownloadClock,
    ) -> Result<JobId, DownloadPlanError> {
        self.enqueue_planned_to(
            post,
            options,
            query,
            clock,
            self.inner.store.clone(),
            Privacy::Normal,
        )
    }

    pub(crate) fn enqueue_planned_to(
        &self,
        post: Post,
        options: DownloadOptions,
        query: Option<Vec<Tag>>,
        clock: DownloadClock,
        store: Arc<dyn QueueDownloadStore>,
        privacy: Privacy,
    ) -> Result<JobId, DownloadPlanError> {
        self.enqueue_with(
            post,
            store,
            Some(PendingPlan {
                options,
                query,
                clock,
            }),
            privacy,
        )
    }

    fn enqueue_with(
        &self,
        post: Post,
        store: Arc<dyn QueueDownloadStore>,
        pending_plan: Option<PendingPlan>,
        privacy: Privacy,
    ) -> Result<JobId, DownloadPlanError> {
        let mut jobs = self.inner.jobs.lock().unwrap();
        if let Some(id) = jobs.active_job(&post.id, privacy) {
            return Ok(id);
        }
        let id = jobs.push(post, store, pending_plan, privacy)?;
        jobs.view
            .send_modify(|view| view.push(jobs.entries[id.0].job.clone()));
        self.inner.start_ready(&mut jobs);
        Ok(id)
    }

    pub(crate) fn enqueue_batch(
        &self,
        posts: impl IntoIterator<Item = Option<Post>>,
        options: DownloadOptions,
        query: Option<Vec<Tag>>,
        clock: DownloadClock,
        store: Arc<dyn QueueDownloadStore>,
        privacy: Privacy,
    ) -> Vec<BatchEnqueue> {
        let mut jobs = self.inner.jobs.lock().unwrap();
        let start = jobs.entries.len();
        let mut active: HashSet<_> = jobs
            .entries
            .iter()
            .filter(|entry| entry.privacy == privacy && entry.job.state.active())
            .map(|entry| entry.job.post.clone())
            .collect();
        let results = posts
            .into_iter()
            .map(|post| {
                let Some(post) = post else {
                    return BatchEnqueue::Unavailable;
                };
                let id = post.id.clone();
                if active.contains(&id) {
                    return BatchEnqueue::Active;
                }
                let plan = PendingPlan {
                    options: options.clone(),
                    query: query.clone(),
                    clock: clock.clone(),
                };
                if jobs.push(post, store.clone(), Some(plan), privacy).is_err() {
                    return BatchEnqueue::Unavailable;
                }
                active.insert(id);
                BatchEnqueue::Added
            })
            .collect();
        if jobs.entries.len() > start {
            jobs.view.send_modify(|view| {
                view.extend(jobs.entries[start..].iter().map(|entry| entry.job.clone()));
            });
            self.inner.start_ready(&mut jobs);
        }
        results
    }

    /// Requested cancellation becomes terminal only after any outstanding disk work drains.
    pub fn cancel(&self, id: JobId) -> CancelResult {
        self.inner.jobs.lock().unwrap().cancel(id)
    }

    pub fn library_candidate(&self, id: JobId) -> Option<(Arc<Post>, SavedFile)> {
        let jobs = self.inner.jobs.lock().unwrap();
        let entry = jobs.entries.get(id.0)?;
        if !entry.job.can_add_to_library {
            return None;
        }
        Some((entry.post.clone(), entry.job.saved_file.clone()?))
    }

    pub fn mark_in_library(&self, id: JobId) {
        let mut jobs = self.inner.jobs.lock().unwrap();
        if let Some(entry) = jobs.entries.get_mut(id.0) {
            entry.job.can_add_to_library = false;
            jobs.publish(id);
        }
    }

    pub fn retry(&self, id: JobId) -> Result<(), RetryError> {
        let mut jobs = self.inner.jobs.lock().unwrap();
        let entry = jobs.entries.get(id.0).ok_or(RetryError::UnknownJob)?;
        if !matches!(
            entry.job.state,
            DownloadState::Cancelled | DownloadState::Failed(_)
        ) {
            return Err(RetryError::InvalidState);
        }
        if let Some(other) = jobs.active_job(&entry.post.id, entry.privacy) {
            return Err(RetryError::PostActive(other));
        }
        let job = &mut jobs.entries[id.0].job;
        job.failed_at = None;
        job.state = DownloadState::Queued;
        if job.saved_file.is_none() {
            job.attempt = 0;
            job.bytes_written = 0;
            job.total_bytes = None;
        }
        jobs.publish(id);
        jobs.ready.push_back(id);
        self.inner.start_ready(&mut jobs);
        Ok(())
    }
}

impl Drop for DownloadQueue {
    fn drop(&mut self) {
        let mut jobs = self.inner.jobs.lock().unwrap();
        for index in 0..jobs.entries.len() {
            jobs.cancel(JobId(index));
        }
    }
}

impl Queue {
    fn start_ready(self: &Arc<Self>, jobs: &mut Jobs) {
        while jobs.running < self.limit.get() {
            let Some(id) = jobs.ready.pop_front() else {
                break;
            };
            let entry = &mut jobs.entries[id.0];
            if let Some(plan) = &entry.pending_plan {
                match plan
                    .options
                    .destination(&entry.post.id, plan.query.as_deref(), || (plan.clock)())
                {
                    Ok(destination) => {
                        entry.job.destination = Some(destination);
                        entry.pending_plan = None;
                    }
                    Err(error) => {
                        entry.job.failed_at = Some(std::time::SystemTime::now());
                        entry.job.state = DownloadState::Failed(Arc::new(error.into()));
                        jobs.publish(id);
                        continue;
                    }
                }
            }
            let queue = Arc::downgrade(self);
            let control = DownloadControl::new(move |bytes, total| {
                if let Some(queue) = queue.upgrade() {
                    let mut jobs = queue.jobs.lock().unwrap();
                    let job = &mut jobs.entries[id.0].job;
                    job.bytes_written = bytes;
                    job.total_bytes = total;
                    jobs.publish(id);
                }
            });
            if entry.job.saved_file.is_none() {
                entry.job.attempt += 1;
                entry.job.bytes_written = 0;
                entry.job.total_bytes = None;
            }
            entry.job.state = DownloadState::Running;
            entry.control = Some(control.clone());
            jobs.running += 1;
            jobs.publish(id);
            let queue = self.clone();
            tokio::spawn(async move {
                let result = queue.download(id, &control).await;
                queue.finish(id, result);
            });
        }
    }

    async fn download(
        &self,
        id: JobId,
        control: &DownloadControl,
    ) -> Result<DownloadedPost, DownloadError> {
        let (post, job, store, prepared, privacy) = {
            let jobs = self.jobs.lock().unwrap();
            let entry = &jobs.entries[id.0];
            (
                entry.post.clone(),
                entry.job.clone(),
                entry.store.clone(),
                entry.prepared_store.clone(),
                entry.privacy,
            )
        };
        let file = match job.saved_file {
            Some(file) => {
                control.begin_publication()?;
                file
            }
            None => {
                let url = match job.quality {
                    DownloadQuality::Original => post.download_url()?,
                    DownloadQuality::Sample => post
                        .sample_url()
                        .ok_or(DownloadPlanError::MissingSampleAndOriginal)?,
                };
                let writer = match (prepared, job.destination) {
                    (Some(writer), _) => {
                        writer.validate_destination().await?;
                        writer
                    }
                    (None, Some(destination)) => {
                        let writer = store.for_destination(&destination).await?;
                        self.jobs.lock().unwrap().entries[id.0].prepared_store =
                            Some(writer.clone());
                        writer
                    }
                    (None, None) => store.clone(),
                };
                let original = control.read(self.source.open(url)).await?;
                writer.save_controlled(&post.id, original, control).await?
            }
        };
        finish_download(&post, store.as_ref(), file, privacy).await
    }

    fn finish(self: &Arc<Self>, id: JobId, result: Result<DownloadedPost, DownloadError>) {
        let mut jobs = self.jobs.lock().unwrap();
        jobs.running -= 1;
        let entry = &mut jobs.entries[id.0];
        entry.control = None;
        entry.job.state = match result {
            _ if matches!(entry.job.state, DownloadState::Cancelling) => DownloadState::Cancelled,
            Ok(downloaded) => {
                entry.job.bytes_written = downloaded.file.bytes_written;
                entry.job.saved_file = Some(downloaded.file);
                entry.job.can_add_to_library = entry.privacy == Privacy::Private;
                DownloadState::Succeeded
            }
            Err(error) => {
                if let Some(delay) =
                    retry_delay(&error, entry.job.attempt, entry.job.destination.is_some())
                {
                    self.schedule_retry(entry, delay);
                    DownloadState::WaitingRetry { delay }
                } else {
                    if let DownloadError::Metadata { file, .. } = &error {
                        entry.job.saved_file = Some(file.clone());
                    }
                    entry.job.failed_at = Some(std::time::SystemTime::now());
                    DownloadState::Failed(Arc::new(error))
                }
            }
        };
        jobs.publish(id);
        self.start_ready(&mut jobs);
    }

    fn schedule_retry(self: &Arc<Self>, entry: &mut Entry, delay: Duration) {
        // An unrepresentable server deadline can still be cancelled explicitly.
        let Some(deadline) = Instant::now().checked_add(delay) else {
            return;
        };
        let queue = self.clone();
        let id = entry.job.id;
        entry.timer = Some(
            tokio::spawn(async move {
                tokio::time::sleep_until(deadline).await;
                let mut jobs = queue.jobs.lock().unwrap();
                let entry = &mut jobs.entries[id.0];
                // Cancellation and an explicit retry can race a timer already waiting for this lock.
                if entry.timer.as_ref().map(AbortHandle::id) != Some(tokio::task::id()) {
                    return;
                }
                entry.timer = None;
                entry.job.state = DownloadState::Queued;
                jobs.publish(id);
                jobs.ready.push_back(id);
                queue.start_ready(&mut jobs);
            })
            .abort_handle(),
        );
    }
}

fn retry_delay(error: &DownloadError, attempt: u8, planned: bool) -> Option<Duration> {
    let max_attempts = if planned { 4 } else { 3 };
    if attempt >= max_attempts {
        return None;
    }
    let base = Duration::from_secs(u64::from(attempt));
    let DownloadError::Original(error) = error else {
        return None;
    };
    let (status, delay) = match error {
        OriginalError::Transport(TransportKind::Tls) if planned => return None,
        OriginalError::Transport(_) => return Some(base),
        OriginalError::HttpStatus(status) => (*status, base),
        OriginalError::RetryAfter {
            status,
            retry_after,
        } => (*status, base.max(*retry_after)),
        _ => return None,
    };
    matches!(status, 408 | 429 | 500 | 502 | 503 | 504).then_some(delay)
}
