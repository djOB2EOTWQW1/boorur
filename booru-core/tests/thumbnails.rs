use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use booru_core::{
    Post, PostId, Rating, SiteId, ThumbnailCache, ThumbnailCacheError, ThumbnailError,
    ThumbnailRequest, ThumbnailSession, ThumbnailSource, ThumbnailState,
};
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;

type Reply = oneshot::Sender<Result<Vec<u8>, ThumbnailError>>;

struct Source(mpsc::UnboundedSender<(String, Reply)>);

#[async_trait]
impl ThumbnailSource for Source {
    async fn fetch(&self, url: &str) -> Result<Vec<u8>, ThumbnailError> {
        let (reply, result) = oneshot::channel();
        self.0.send((url.into(), reply)).unwrap();
        result.await.unwrap()
    }
}

#[derive(Default)]
struct Cache {
    reads: Mutex<Vec<ThumbnailRequest>>,
    writes: Mutex<Vec<String>>,
    fail: bool,
}

#[async_trait]
impl ThumbnailCache for Cache {
    async fn get(&self, r: &ThumbnailRequest) -> Result<Option<Vec<u8>>, ThumbnailCacheError> {
        self.reads.lock().unwrap().push(r.clone());
        if self.fail {
            Err(ThumbnailCacheError::Read(booru_core::StoreIssue::Other))
        } else {
            Ok(None)
        }
    }
    async fn put(&self, r: &ThumbnailRequest, _: Arc<[u8]>) -> Result<(), ThumbnailCacheError> {
        self.writes.lock().unwrap().push(r.preview_url().into());
        if self.fail {
            Err(ThumbnailCacheError::Write(booru_core::StoreIssue::Other))
        } else {
            Ok(())
        }
    }
}

fn post(id: u64, url: Option<&str>) -> Post {
    Post::new(
        PostId {
            site: SiteId::new("one").unwrap(),
            number: id,
        },
        vec![],
        Rating::Safe,
        url.map(str::to_owned),
        Some("original".into()),
    )
}

async fn next(calls: &mut mpsc::UnboundedReceiver<(String, Reply)>) -> (String, Reply) {
    timeout(Duration::from_secs(3), calls.recv())
        .await
        .unwrap()
        .unwrap()
}

#[tokio::test]
async fn reorder_and_scroll_keep_active_work_and_cancel_queued_and_inflight_cards() {
    let (source, mut calls) = mpsc::unbounded_channel();
    let cache = Arc::new(Cache::default());
    let mut session = ThumbnailSession::with_limit(
        Arc::new(Source(source)),
        cache.clone(),
        2.try_into().unwrap(),
    );
    let mut view = session.subscribe();
    let posts = [
        post(1, Some("a")),
        post(2, Some("b")),
        post(3, Some("c")),
        post(4, Some("d")),
        post(5, None),
    ];
    session.set_visible(&posts);
    let mut active = HashMap::from([next(&mut calls).await, next(&mut calls).await]);
    assert!(active.contains_key("a") && active.contains_key("b"));
    assert_eq!(view.borrow()[2].state, ThumbnailState::Queued);
    assert_eq!(view.borrow()[4].state, ThumbnailState::MissingPreview);
    session.set_visible(&[
        posts[1].clone(),
        posts[1].clone(),
        posts[0].clone(),
        posts[3].clone(),
        posts[4].clone(),
        posts[2].clone(),
    ]);
    session.set_visible(&[
        posts[1].clone(),
        posts[3].clone(),
        posts[4].clone(),
        post(6, Some("e")),
    ]);
    let (url, mut d) = next(&mut calls).await;
    assert_eq!(url, "d");
    assert!(active["a"].is_closed());
    assert!(!active["b"].is_closed());
    assert_eq!(view.borrow().len(), 4);
    active.remove("b").unwrap().send(Ok(vec![2])).unwrap();
    let (url, mut e) = next(&mut calls).await;
    assert_eq!(url, "e");
    assert_eq!(
        view.borrow_and_update()[0].state,
        ThumbnailState::Ready(Arc::from([2]))
    );
    // Closing also discards a queued card.
    session.set_visible(&[posts[3].clone(), post(6, Some("e")), post(7, Some("f"))]);
    drop(session);
    timeout(Duration::from_secs(3), async {
        d.closed().await;
        e.closed().await;
    })
    .await
    .unwrap();
    assert!(calls.try_recv().is_err());
    let reads: Vec<_> = cache
        .reads
        .lock()
        .unwrap()
        .iter()
        .map(|r| r.preview_url().to_owned())
        .collect();
    assert_eq!(reads.len(), 4);
    assert!(
        reads
            .iter()
            .all(|u| ["a", "b", "d", "e"].contains(&u.as_str()))
    );
    assert_eq!(cache.writes.lock().unwrap().as_slice(), ["b"]);
}

#[tokio::test]
async fn changed_url_discards_old_result_and_cache_errors_preserve_fetched_bytes() {
    let (source, mut calls) = mpsc::unbounded_channel();
    let cache = Arc::new(Cache {
        fail: true,
        ..Cache::default()
    });
    let mut session = ThumbnailSession::new(Arc::new(Source(source)), cache.clone());
    let mut view = session.subscribe();
    session.set_visible(&[post(1, Some("old"))]);
    let (_, old) = next(&mut calls).await;
    // The old reply is ready but its task hasn't been polled yet.
    old.send(Ok(vec![1])).unwrap();
    session.set_visible(&[post(1, Some("new"))]);
    let (url, new) = next(&mut calls).await;
    assert_eq!(url, "new");
    new.send(Ok(vec![2])).unwrap();
    timeout(
        Duration::from_secs(3),
        view.wait_for(|v| matches!(v[0].state, ThumbnailState::Ready(_))),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        view.borrow()[0].state,
        ThumbnailState::Ready(Arc::from([2]))
    );
    assert_eq!(
        view.borrow()[0].cache_errors,
        [
            ThumbnailCacheError::Read(booru_core::StoreIssue::Other),
            ThumbnailCacheError::Write(booru_core::StoreIssue::Other)
        ]
    );
    assert_eq!(cache.writes.lock().unwrap().as_slice(), ["new"]);
}

#[tokio::test]
async fn default_starts_four_and_failures_release_capacity_and_can_retry_on_reentry() {
    let (source, mut calls) = mpsc::unbounded_channel();
    let cache = Arc::new(Cache::default());
    let mut session = ThumbnailSession::new(Arc::new(Source(source)), cache.clone());
    let mut view = session.subscribe();
    let posts: Vec<_> = ["a", "b", "c", "d", "e"]
        .iter()
        .enumerate()
        .map(|(i, u)| post(i as u64, Some(u)))
        .collect();
    session.set_visible(&posts);
    let mut active = HashMap::new();
    for _ in 0..4 {
        let (url, reply) = next(&mut calls).await;
        active.insert(url, reply);
    }
    assert!(calls.try_recv().is_err());
    assert_eq!(view.borrow()[4].state, ThumbnailState::Queued);
    active
        .remove("a")
        .unwrap()
        .send(Err(ThumbnailError::HttpStatus(404)))
        .unwrap();
    let (url, _last) = next(&mut calls).await;
    assert_eq!(url, "e");
    assert_eq!(
        view.borrow()[0].state,
        ThumbnailState::Failed(ThumbnailError::HttpStatus(404))
    );
    session.set_visible(&[]);
    session.set_visible(&posts[..1]);
    let (url, retry) = next(&mut calls).await;
    assert_eq!(url, "a");
    retry.send(Ok(vec![])).unwrap();
    timeout(
        Duration::from_secs(3),
        view.wait_for(|v| matches!(v[0].state, ThumbnailState::Failed(ThumbnailError::Empty))),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(cache.writes.lock().unwrap().is_empty());
}
