use std::{future::pending, num::NonZeroUsize, sync::Arc, time::Duration};

use async_trait::async_trait;
use booru_core::{
    CancelResult, DownloadControl, DownloadError, DownloadJob, DownloadQueue, DownloadState,
    DownloadStore, DownloadStoreError, DownloadUnavailable, JobId, Original, OriginalBody,
    OriginalError, OriginalSource, Post, PostId, QueueDownloadStore, Rating, RetryError, SavedFile,
    SiteId,
};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::{advance, timeout};

type Request = (String, oneshot::Sender<Result<Original, OriginalError>>);

struct Source(mpsc::UnboundedSender<Request>);

#[async_trait]
impl OriginalSource for Source {
    async fn open(&self, url: &str) -> Result<Original, OriginalError> {
        let (reply, result) = oneshot::channel();
        self.0.send((url.into(), reply)).unwrap();
        result.await.unwrap()
    }
}

struct Unread;
#[async_trait]
impl OriginalBody for Unread {
    async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, OriginalError> {
        panic!("probe store does not read a body")
    }
}

struct Store {
    published: Option<mpsc::UnboundedSender<oneshot::Sender<()>>>,
}

#[async_trait]
impl DownloadStore for Store {
    async fn save_original(&self, _: &PostId, _: Original) -> Result<SavedFile, DownloadError> {
        panic!("queue should use controlled storage")
    }
    async fn save_metadata(&self, _: &Post) -> Result<(), DownloadStoreError> {
        Ok(())
    }
}
#[async_trait]
impl QueueDownloadStore for Store {
    async fn for_destination(
        &self,
        _: &booru_core::DownloadDestination,
    ) -> Result<Arc<dyn QueueDownloadStore>, DownloadError> {
        Ok(Arc::new(Self {
            published: self.published.clone(),
        }))
    }
    async fn save_controlled(
        &self,
        _: &PostId,
        _: Original,
        control: &DownloadControl,
    ) -> Result<SavedFile, DownloadError> {
        control.progress(4, Some(8));
        if let Some(published) = &self.published {
            control.begin_publication()?;
            let (done, wait) = oneshot::channel();
            published.send(done).unwrap();
            wait.await.unwrap();
            Ok(SavedFile {
                published_metadata: None,
                bytes_written: 8,
                path: "image".into(),
            })
        } else {
            // Hold the read open until the test cancels it.
            control.read(pending()).await
        }
    }
}

fn post(id: u64) -> Post {
    Post::new(
        PostId {
            site: SiteId::new("one").unwrap(),
            number: id,
        },
        vec![],
        Rating::General,
        None,
        Some(id.to_string()),
    )
}

async fn job(
    rx: &mut watch::Receiver<Vec<DownloadJob>>,
    id: JobId,
    predicate: impl Fn(&DownloadJob) -> bool,
) -> DownloadJob {
    let snapshot = timeout(
        Duration::from_secs(5),
        rx.wait_for(|jobs| jobs.iter().any(|j| j.id == id && predicate(j))),
    )
    .await
    .unwrap()
    .unwrap();
    snapshot.iter().find(|j| j.id == id).unwrap().clone()
}

fn setup() -> (DownloadQueue, mpsc::UnboundedReceiver<Request>) {
    let (source, rx) = mpsc::unbounded_channel();
    (
        DownloadQueue::new(
            Arc::new(Source(source)),
            Arc::new(Store { published: None }),
        ),
        rx,
    )
}

async fn request(
    rx: &mut mpsc::UnboundedReceiver<Request>,
    id: u64,
) -> oneshot::Sender<Result<Original, OriginalError>> {
    let (url, tx) = timeout(Duration::from_secs(1), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(url, id.to_string());
    tx
}

fn opened() -> Result<Original, OriginalError> {
    Ok(Original {
        extension: None,
        body: Box::new(Unread),
    })
}

#[tokio::test(start_paused = true)]
async fn fifo_deduplicates_and_cancel_drains_before_next_start() {
    let (queue, mut requests) = setup();
    let mut view = queue.subscribe();
    let first = queue.enqueue(post(1));
    let second = queue.enqueue(post(2));
    assert_eq!(queue.enqueue(post(1)), first);
    let third = queue.enqueue(post(3));
    let fourth = queue.enqueue(post(4));
    let mut first_request = request(&mut requests, 1).await;
    let second_request = request(&mut requests, 2).await;
    assert!(requests.try_recv().is_err());
    assert_eq!(queue.cancel(third), CancelResult::Requested);
    queue.retry(third).unwrap(); // Rejoins behind the fourth job.
    assert_eq!(queue.cancel(first), CancelResult::Requested);
    first_request.closed().await;
    job(&mut view, first, |j| {
        matches!(j.state, DownloadState::Cancelled)
    })
    .await;
    let fourth_request = request(&mut requests, 4).await;
    assert!(
        second_request
            .send(Err(OriginalError::HttpStatus(404)))
            .is_ok()
    );
    job(&mut view, second, |j| matches!(&j.state, DownloadState::Failed(e) if matches!(e.as_ref(), DownloadError::Original(OriginalError::HttpStatus(404))))).await;
    let mut third_request = request(&mut requests, 3).await;
    assert_eq!(queue.retry(fourth), Err(RetryError::InvalidState));
    let new_second = queue.enqueue(post(2));
    assert_eq!(queue.retry(second), Err(RetryError::PostActive(new_second)));
    assert!(fourth_request.send(opened()).is_ok());
    job(&mut view, fourth, |j| {
        j.bytes_written == 4 && j.total_bytes == Some(8)
    })
    .await;
    drop(queue);
    third_request.closed().await;
    for id in [third, fourth, new_second] {
        job(&mut view, id, |j| {
            matches!(j.state, DownloadState::Cancelled)
        })
        .await;
    }
    assert!(requests.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn retry_delays_release_slot_and_limit_each_run_to_three_attempts() {
    let (source, mut requests) = mpsc::unbounded_channel();
    let queue = DownloadQueue::with_limit(
        Arc::new(Source(source)),
        Arc::new(Store { published: None }),
        NonZeroUsize::MIN,
    );
    let mut view = queue.subscribe();
    let id = queue.enqueue(post(1));
    let other = queue.enqueue(post(2));
    for (attempt, error, delay) in [
        (
            1,
            OriginalError::Transport(booru_core::TransportKind::Other),
            1,
        ),
        (2, OriginalError::HttpStatus(503), 2),
    ] {
        assert!(request(&mut requests, 1).await.send(Err(error)).is_ok());
        job(&mut view, id, |j| matches!(j.state, DownloadState::WaitingRetry { delay: d } if d == Duration::from_secs(delay)) && j.attempt == attempt).await;
        if attempt == 1 {
            let mut active = request(&mut requests, 2).await;
            queue.cancel(other);
            active.closed().await;
        }
        advance(Duration::from_millis(delay * 1000 - 1)).await;
        tokio::task::yield_now().await;
        assert!(requests.try_recv().is_err());
        advance(Duration::from_millis(1)).await;
    }
    assert!(
        request(&mut requests, 1)
            .await
            .send(Err(OriginalError::HttpStatus(500)))
            .is_ok()
    );
    job(&mut view, id, |j| {
        j.attempt == 3 && matches!(j.state, DownloadState::Failed(_))
    })
    .await;
    advance(Duration::from_secs(100)).await;
    assert!(requests.try_recv().is_err());
    queue.retry(id).unwrap();
    let _active = request(&mut requests, 1).await;
    job(&mut view, id, |j| j.attempt == 1 && j.bytes_written == 0).await;
}

#[tokio::test(start_paused = true)]
async fn retry_after_sets_a_floor_and_cancel_invalidates_the_timer() {
    let (queue, mut requests) = setup();
    let mut view = queue.subscribe();
    let id = queue.enqueue(post(1));
    for attempt in 1..=2 {
        let delay = Duration::from_secs(15);
        assert!(
            request(&mut requests, 1)
                .await
                .send(Err(OriginalError::RetryAfter {
                    status: 429,
                    retry_after: delay
                }))
                .is_ok()
        );
        job(&mut view, id, |j| {
            matches!(j.state, DownloadState::WaitingRetry { delay: d } if d == delay)
                && j.attempt == attempt
        })
        .await;
        advance(delay - Duration::from_millis(1)).await;
        tokio::task::yield_now().await;
        assert!(requests.try_recv().is_err());
        if attempt == 2 {
            assert_eq!(queue.cancel(id), CancelResult::Requested);
        }
        advance(Duration::from_millis(1)).await;
    }
    advance(Duration::from_secs(30)).await;
    job(&mut view, id, |j| {
        matches!(j.state, DownloadState::Cancelled)
    })
    .await;
    assert!(requests.try_recv().is_err());
}

#[tokio::test]
async fn publication_wins_cancel_race_and_missing_url_never_opens() {
    let (tx, mut requests) = mpsc::unbounded_channel();
    let (published, mut commits) = mpsc::unbounded_channel();
    let queue = DownloadQueue::new(
        Arc::new(Source(tx)),
        Arc::new(Store {
            published: Some(published),
        }),
    );
    let mut view = queue.subscribe();
    let unavailable = Post::new(post(2).id, vec![], Rating::General, None, None);
    let missing = queue.enqueue(unavailable);
    job(&mut view, missing, |j| matches!(&j.state, DownloadState::Failed(e) if matches!(e.as_ref(), DownloadError::Unavailable(DownloadUnavailable::MissingOriginalUrl)))).await;
    assert!(requests.try_recv().is_err());
    let id = queue.enqueue(post(1));
    assert!(request(&mut requests, 1).await.send(opened()).is_ok());
    let finish = commits.recv().await.unwrap();
    assert_eq!(queue.cancel(id), CancelResult::TooLate);
    finish.send(()).unwrap();
    let done = job(&mut view, id, |j| {
        matches!(j.state, DownloadState::Succeeded)
    })
    .await;
    assert_eq!(done.bytes_written, done.saved_file.unwrap().bytes_written);
}

#[tokio::test(start_paused = true)]
async fn planned_sample_uses_four_attempts_and_keeps_first_start_date() {
    use booru_core::{
        DownloadDate, DownloadOptions, DownloadQuality, DownloadRoot, DownloadTemplate,
    };
    use std::sync::atomic::{AtomicU8, Ordering};
    let (queue, mut requests) = setup();
    let mut view = queue.subscribe();
    queue.enqueue(post(1));
    queue.enqueue(post(2));
    let blocked = request(&mut requests, 1).await;
    let _second = request(&mut requests, 2).await;
    let day = Arc::new(AtomicU8::new(13));
    let clock = {
        let day = day.clone();
        Arc::new(move || DownloadDate::new(2054, 2, day.load(Ordering::Relaxed)))
    };
    let options = DownloadOptions {
        root: DownloadRoot::manual(std::env::temp_dir()).unwrap(),
        quality: DownloadQuality::Sample,
        template: DownloadTemplate::by_site_and_date(),
    };
    let with_sample = post(3).with_sample(Some("sample-url".into()));
    let id = queue
        .enqueue_planned(with_sample.clone(), options.clone(), None, clock.clone())
        .unwrap();
    day.store(14, Ordering::Relaxed);
    assert_eq!(
        queue
            .enqueue_planned(
                with_sample,
                DownloadOptions {
                    root: DownloadRoot::manual(std::env::temp_dir().join("another-root")).unwrap(),
                    quality: DownloadQuality::Original,
                    template: DownloadTemplate::flat(),
                },
                None,
                clock
            )
            .unwrap(),
        id
    );
    blocked
        .send(Err(OriginalError::HttpStatus(404)))
        .ok()
        .unwrap();
    for attempt in 1..=4 {
        let (url, tx) = requests.recv().await.unwrap();
        assert_eq!(url, "sample-url");
        let error = if attempt == 1 {
            OriginalError::RetryAfter {
                status: 503,
                retry_after: Duration::from_secs(8),
            }
        } else {
            OriginalError::HttpStatus(503)
        };
        tx.send(Err(error)).ok().unwrap();
        let state = job(&mut view, id, |j| {
            j.attempt == attempt
                && matches!(
                    j.state,
                    DownloadState::WaitingRetry { .. } | DownloadState::Failed(_)
                )
        })
        .await;
        assert_eq!(state.quality, DownloadQuality::Sample);
        assert!(
            state
                .destination
                .unwrap()
                .folders()
                .ends_with("one/14.02.2054")
        );
        day.store(15, Ordering::Relaxed);
        if attempt < 4 {
            let expected = Duration::from_secs(if attempt == 1 { 8 } else { attempt.into() });
            assert!(
                matches!(state.state, DownloadState::WaitingRetry { delay } if delay == expected)
            );
            advance(expected - Duration::from_millis(1)).await;
            tokio::task::yield_now().await;
            assert!(requests.try_recv().is_err());
            advance(Duration::from_millis(1)).await;
        } else {
            assert!(matches!(state.state, DownloadState::Failed(_)));
        }
    }
    queue.retry(id).unwrap();
    let (url, _) = requests.recv().await.unwrap();
    assert_eq!(url, "sample-url");
    let state = job(&mut view, id, |j| j.attempt == 1).await;
    assert!(
        state
            .destination
            .unwrap()
            .folders()
            .ends_with("one/14.02.2054")
    );
}
