use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use tokio::sync::{Notify, Semaphore, watch};
use tokio::task::{AbortHandle, JoinHandle, JoinSet};

use crate::{Post, PostId};

pub const MAX_THUMBNAIL_BYTES: usize = 8 * 1024 * 1024;
pub(crate) const DEFAULT_CONCURRENCY: NonZeroUsize = NonZeroUsize::new(4).unwrap();

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ThumbnailError {
    #[error("thumbnail request failed: {0}")]
    Transport(crate::TransportKind),
    #[error("unexpected thumbnail HTTP status {0}")]
    HttpStatus(u16),
    #[error("thumbnail returned HTTP {status} with Retry-After {retry_after:?}")]
    RetryAfter {
        status: u16,
        retry_after: std::time::Duration,
    },
    #[error("invalid thumbnail URL")]
    InvalidUrl,
    #[error("invalid thumbnail: {0}")]
    InvalidResponse(crate::ResponseIssue),
    #[error("empty thumbnail")]
    Empty,
    #[error("thumbnail exceeds the size limit")]
    TooLarge,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ThumbnailCacheError {
    #[error("could not read thumbnail cache: {0}")]
    Read(crate::StoreIssue),
    #[error("could not write thumbnail cache: {0}")]
    Write(crate::StoreIssue),
}

/// Identifies one load attempt, including across a change back to an old URL.
#[derive(Debug, Clone)]
pub struct ThumbnailRequest {
    post: PostId,
    preview_url: String,
    current: Arc<AtomicBool>,
}

impl ThumbnailRequest {
    pub fn post(&self) -> &PostId {
        &self.post
    }

    pub fn preview_url(&self) -> &str {
        &self.preview_url
    }

    /// True until the attempt completes, is replaced, or leaves the viewport.
    pub fn is_current(&self) -> bool {
        self.current.load(Ordering::Acquire)
    }

    fn retire(&self) {
        self.current.store(false, Ordering::Release);
    }
}

#[async_trait]
pub trait ThumbnailSource: Send + Sync {
    /// Fetch one complete preview. Dropping this future cancels the transfer.
    async fn fetch(&self, preview_url: &str) -> Result<Vec<u8>, ThumbnailError>;
}

#[async_trait]
pub trait ThumbnailCache: Send + Sync {
    async fn get(&self, request: &ThumbnailRequest)
    -> Result<Option<Vec<u8>>, ThumbnailCacheError>;

    /// Serialize writes and check is_current inside that serialization boundary.
    /// A blocking write may outlive the async task which submitted it.
    async fn put(
        &self,
        request: &ThumbnailRequest,
        bytes: Arc<[u8]>,
    ) -> Result<(), ThumbnailCacheError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThumbnailState {
    Queued,
    Loading,
    MissingPreview,
    Ready(Arc<[u8]>),
    Failed(ThumbnailError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThumbnailCard {
    pub post: PostId,
    pub preview_url: Option<String>,
    pub state: ThumbnailState,
    pub cache_errors: Vec<ThumbnailCacheError>,
}

struct Running {
    request: ThumbnailRequest,
    task: AbortHandle,
}

impl Running {
    fn cancel(&self) {
        self.request.retire();
        self.task.abort();
    }
}

struct Queue {
    fresh: HashSet<PostId>,
    view: watch::Sender<Vec<ThumbnailCard>>,
    running: HashMap<PostId, Running>,
    closed: bool,
}

struct Loader {
    source: Arc<dyn ThumbnailSource>,
    cache: Arc<dyn ThumbnailCache>,
    limit: NonZeroUsize,
    budget: Option<Arc<Semaphore>>,
    queue: Mutex<Queue>,
    changed: Notify,
}

/// One results view. Submit only visible posts from the filtered result of search_posts.
pub struct ThumbnailSession {
    loader: Arc<Loader>,
    dispatcher: Option<JoinHandle<()>>,
}

impl ThumbnailSession {
    pub fn new(source: Arc<dyn ThumbnailSource>, cache: Arc<dyn ThumbnailCache>) -> Self {
        Self::with_limit(source, cache, DEFAULT_CONCURRENCY)
    }

    pub fn with_limit(
        source: Arc<dyn ThumbnailSource>,
        cache: Arc<dyn ThumbnailCache>,
        limit: NonZeroUsize,
    ) -> Self {
        Self::with_budget(source, cache, limit, None)
    }

    pub(crate) fn with_budget(
        source: Arc<dyn ThumbnailSource>,
        cache: Arc<dyn ThumbnailCache>,
        limit: NonZeroUsize,
        budget: Option<Arc<Semaphore>>,
    ) -> Self {
        Self {
            loader: Arc::new(Loader {
                source,
                cache,
                limit,
                budget,
                queue: Mutex::new(Queue {
                    fresh: HashSet::new(),
                    view: watch::Sender::new(Vec::new()),
                    running: HashMap::new(),
                    closed: false,
                }),
                changed: Notify::new(),
            }),
            dispatcher: None,
        }
    }

    /// Release borrowed snapshots before submitting updates or awaiting changes.
    pub fn subscribe(&self) -> watch::Receiver<Vec<ThumbnailCard>> {
        self.loader.queue.lock().unwrap().view.subscribe()
    }

    pub(crate) fn cached_preview(
        &self,
        post: &Post,
    ) -> impl Future<Output = Result<Option<Arc<[u8]>>, ThumbnailCacheError>> + Send + use<> {
        let post = post.clone();
        let cache = self.loader.cache.clone();
        let view = self.subscribe();
        async move {
            let Some(url) = post.preview_url() else {
                return Ok(None);
            };
            let ready = view.borrow().iter().find_map(|card| {
                if card.post == post.id
                    && card.preview_url.as_deref() == Some(url)
                    && let ThumbnailState::Ready(bytes) = &card.state
                {
                    return Some(bytes.clone());
                }
                None
            });
            if ready.is_some() {
                return Ok(ready);
            }
            let request = ThumbnailRequest {
                post: post.id.clone(),
                preview_url: url.into(),
                current: Arc::new(AtomicBool::new(true)),
            };
            Ok(cache
                .get(&request)
                .await?
                .filter(|bytes| (1..=MAX_THUMBNAIL_BYTES).contains(&bytes.len()))
                .map(Arc::from))
        }
    }

    /// Replace the viewport in display order. The first occurrence of each post wins.
    /// Call from a Tokio runtime. Leaving and re-entering retries failed cards.
    pub(crate) fn retry(&mut self, id: &PostId) -> bool {
        let mut queue = self.loader.queue.lock().unwrap();
        let changed = queue.view.send_if_modified(|cards| {
            let Some(card) = cards.iter_mut().find(|c| &c.post == id) else {
                return false;
            };
            if !matches!(
                card.state,
                ThumbnailState::Failed(_) | ThumbnailState::Ready(_)
            ) {
                return false;
            }
            card.state = ThumbnailState::Queued;
            card.cache_errors.clear();
            true
        });
        if changed {
            queue.fresh.insert(id.clone());
            self.loader.changed.notify_one();
        }
        changed
    }
    pub fn set_visible(&mut self, posts: &[Post]) {
        self.set_visible_posts(posts.iter());
    }

    pub(crate) fn set_visible_posts<'a>(&mut self, posts: impl Iterator<Item = &'a Post> + Clone) {
        let mut queue = self.loader.queue.lock().unwrap();
        if queue
            .view
            .borrow()
            .iter()
            .map(|c| (&c.post, c.preview_url.as_deref()))
            .eq(posts.clone().map(|p| (&p.id, p.preview_url())))
        {
            return;
        }
        let mut previous: HashMap<_, _> = queue
            .view
            .borrow()
            .iter()
            .cloned()
            .map(|card| (card.post.clone(), card))
            .collect();
        let mut seen = HashSet::new();
        let mut cards = Vec::new();
        for post in posts.filter(|post| seen.insert(&post.id)) {
            if let Some(card) = previous.remove(&post.id)
                && card.preview_url.as_deref() == post.preview_url()
            {
                cards.push(card);
                continue;
            }
            if let Some(old) = queue.running.remove(&post.id) {
                old.cancel();
            }
            cards.push(ThumbnailCard {
                post: post.id.clone(),
                preview_url: post.preview_url().map(str::to_owned),
                state: if post.preview_url().is_some() {
                    ThumbnailState::Queued
                } else {
                    ThumbnailState::MissingPreview
                },
                cache_errors: Vec::new(),
            });
        }
        for id in previous.keys() {
            if let Some(old) = queue.running.remove(id) {
                old.cancel();
            }
        }
        queue.fresh.retain(|id| seen.contains(id));
        queue.view.send_replace(cards);
        drop(queue);
        if self.dispatcher.is_none() {
            self.dispatcher = Some(tokio::spawn(self.loader.clone().dispatch()));
        }
        self.loader.changed.notify_one();
    }
}

impl Drop for ThumbnailSession {
    fn drop(&mut self) {
        let mut queue = self.loader.queue.lock().unwrap();
        queue.closed = true;
        queue.view.send_replace(Vec::new());
        for (_, running) in queue.running.drain() {
            running.cancel();
        }
        if let Some(task) = self.dispatcher.take() {
            task.abort();
        }
    }
}

impl Loader {
    async fn dispatch(self: Arc<Self>) {
        let mut tasks = JoinSet::new();
        loop {
            {
                let mut queue = self.queue.lock().unwrap();
                if queue.closed {
                    return;
                }
                // Aborted transfers still count until join_next confirms they have stopped.
                let free = self.limit.get() - tasks.len();
                let Queue {
                    running,
                    view,
                    fresh,
                    ..
                } = &mut *queue;
                view.send_if_modified(|cards| {
                    let before = tasks.len();
                    for card in cards
                        .iter_mut()
                        .filter(|c| matches!(c.state, ThumbnailState::Queued))
                        .take(free)
                    {
                        let request = ThumbnailRequest {
                            post: card.post.clone(),
                            preview_url: card
                                .preview_url
                                .clone()
                                .expect("queued card has a preview"),
                            current: Arc::new(AtomicBool::new(true)),
                        };
                        let task = tasks
                            .spawn(self.clone().run(request.clone(), fresh.remove(&card.post)));
                        running.insert(card.post.clone(), Running { request, task });
                        card.state = ThumbnailState::Loading;
                    }
                    before != tasks.len()
                });
            }
            tokio::select! {
                _ = self.changed.notified() => {}
                _ = tasks.join_next(), if !tasks.is_empty() => {}
            }
        }
    }

    async fn run(self: Arc<Self>, request: ThumbnailRequest, fresh: bool) {
        let slot = match &self.budget {
            Some(budget) => Some(budget.acquire().await.expect("preview budget stays open")),
            None => None,
        };
        if !request.is_current() {
            return;
        }
        let mut errors = Vec::new();
        let state = self.load(&request, &mut errors, fresh).await;
        drop(slot);
        if let Some(state) = state {
            let mut queue = self.queue.lock().unwrap();
            if request.is_current() {
                request.retire();
                queue.running.remove(request.post());
                queue.view.send_modify(|cards| {
                    let card = cards.iter_mut().find(|c| c.post == request.post).unwrap();
                    card.state = state;
                    card.cache_errors = errors;
                });
            }
        }
    }

    async fn load(
        &self,
        request: &ThumbnailRequest,
        errors: &mut Vec<ThumbnailCacheError>,
        fresh: bool,
    ) -> Option<ThumbnailState> {
        if !fresh {
            match self.cache.get(request).await {
                Ok(Some(bytes)) if (1..=MAX_THUMBNAIL_BYTES).contains(&bytes.len()) => {
                    return Some(ThumbnailState::Ready(bytes.into()));
                }
                Err(error) => errors.push(error),
                _ => {}
            }
        }
        if !request.is_current() {
            return None;
        }
        let bytes: Arc<[u8]> = match self.source.fetch(request.preview_url()).await {
            Ok(bytes) if bytes.is_empty() => {
                return Some(ThumbnailState::Failed(ThumbnailError::Empty));
            }
            Ok(bytes) if bytes.len() > MAX_THUMBNAIL_BYTES => {
                return Some(ThumbnailState::Failed(ThumbnailError::TooLarge));
            }
            Ok(bytes) => bytes.into(),
            Err(error) => return Some(ThumbnailState::Failed(error)),
        };
        if !request.is_current() {
            return None;
        }
        if let Err(error) = self.cache.put(request, bytes.clone()).await {
            errors.push(error);
        }
        Some(ThumbnailState::Ready(bytes))
    }
}

/// Per-live-tab single-entry cache, bounded by the preview response limit.
/// Dropped with the workers on unload. Never probes the shared disk cache.
#[derive(Default)]
pub(crate) struct PrivateCache(Mutex<Option<CachedPreview>>);
struct CachedPreview {
    post: PostId,
    url: String,
    bytes: Arc<[u8]>,
}
#[async_trait]
impl ThumbnailCache for PrivateCache {
    async fn get(
        &self,
        request: &ThumbnailRequest,
    ) -> Result<Option<Vec<u8>>, ThumbnailCacheError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .as_ref()
            .filter(|v| v.post == request.post && v.url == request.preview_url)
            .map(|v| v.bytes.to_vec()))
    }
    async fn put(
        &self,
        request: &ThumbnailRequest,
        bytes: Arc<[u8]>,
    ) -> Result<(), ThumbnailCacheError> {
        let mut cache = self.0.lock().unwrap();
        if request.is_current() && bytes.len() <= MAX_THUMBNAIL_BYTES {
            *cache = Some(CachedPreview {
                post: request.post.clone(),
                url: request.preview_url.clone(),
                bytes,
            });
        }
        Ok(())
    }
}
