use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use booru_core::{
    Post, PostId, Rating, SiteId, ThumbnailCache, ThumbnailCacheError, ThumbnailError,
    ThumbnailRequest, ThumbnailSession, ThumbnailSource, ThumbnailState,
};
use booru_storage::{AppPaths, CacheKey, CachePolicy, CacheStore, DiskThumbnailCache};
use tokio::sync::oneshot;
use tokio::time::timeout;

struct Source(Mutex<Vec<String>>);

#[async_trait]
impl ThumbnailSource for Source {
    async fn fetch(&self, url: &str) -> Result<Vec<u8>, ThumbnailError> {
        self.0.lock().unwrap().push(url.to_owned());
        Ok(url.as_bytes().into())
    }
}

fn post(site: &str, url: &str) -> Post {
    Post::new(
        PostId {
            site: SiteId::new(site).unwrap(),
            number: 42,
        },
        vec![],
        Rating::General,
        Some(url.into()),
        None,
    )
}

async fn ready(session: &mut ThumbnailSession, posts: &[Post]) {
    let mut view = session.subscribe();
    session.set_visible(posts);
    let value = timeout(
        Duration::from_secs(3),
        view.wait_for(|v| {
            v.len() == posts.len()
                && v.iter()
                    .all(|c| matches!(c.state, ThumbnailState::Ready(_)))
        }),
    )
    .await
    .unwrap()
    .unwrap();
    for (card, post) in value.iter().zip(posts) {
        assert_eq!(card.post, post.id);
        assert!(card.cache_errors.is_empty());
        assert_eq!(
            card.state,
            ThumbnailState::Ready(post.preview_url().unwrap().as_bytes().into())
        );
    }
}

#[tokio::test]
async fn session_reuses_persisted_bytes_across_reopen_and_misses_after_url_change_or_expiry() {
    let temp = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(temp.path(), temp.path(), temp.path());
    let source = Arc::new(Source(Mutex::new(Vec::new())));
    let session = |policy| {
        ThumbnailSession::new(
            source.clone(),
            Arc::new(DiskThumbnailCache::new(
                CacheStore::open(&paths, policy).unwrap(),
            )),
        )
    };
    let posts = [post("one", "a"), post("two", "b")];
    ready(&mut session(CachePolicy::default()), &posts).await;
    assert_eq!(source.0.lock().unwrap().len(), 2);
    source.0.lock().unwrap().clear();
    ready(&mut session(CachePolicy::default()), &posts).await;
    assert!(source.0.lock().unwrap().is_empty());
    let expiring = CachePolicy {
        thumbnail_ttl: Duration::ZERO,
        ..CachePolicy::default()
    };
    let changed = [post("one", "c"), post("two", "b")];
    ready(&mut session(expiring), &changed).await;
    ready(&mut session(CachePolicy::default()), &changed).await;
    assert_eq!(source.0.lock().unwrap().as_slice(), ["c", "c"]);
}

// Hold the old write before it acquires the disk connection. Its retained request
// can reach the real adapter even after the async task has been cancelled.
struct DelayedWrite {
    disk: Arc<DiskThumbnailCache>,
    old: Mutex<Option<oneshot::Sender<ThumbnailRequest>>>,
}

#[async_trait]
impl ThumbnailCache for DelayedWrite {
    async fn get(&self, r: &ThumbnailRequest) -> Result<Option<Vec<u8>>, ThumbnailCacheError> {
        self.disk.get(r).await
    }
    async fn put(&self, r: &ThumbnailRequest, bytes: Arc<[u8]>) -> Result<(), ThumbnailCacheError> {
        if r.preview_url() == "old" {
            self.old
                .lock()
                .unwrap()
                .take()
                .unwrap()
                .send(r.clone())
                .unwrap();
            return std::future::pending().await;
        }
        self.disk.put(r, bytes).await
    }
}

#[tokio::test]
async fn late_old_write_cannot_replace_the_new_url_on_disk() {
    let temp = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(temp.path(), temp.path(), temp.path());
    let disk = Arc::new(DiskThumbnailCache::new(
        CacheStore::open(&paths, CachePolicy::default()).unwrap(),
    ));
    let (send, receive) = oneshot::channel();
    let cache = Arc::new(DelayedWrite {
        disk: disk.clone(),
        old: Mutex::new(Some(send)),
    });
    let mut session = ThumbnailSession::new(Arc::new(Source(Mutex::new(vec![]))), cache);
    session.set_visible(&[post("one", "old")]);
    let old = timeout(Duration::from_secs(3), receive)
        .await
        .unwrap()
        .unwrap();
    let current = post("one", "new");
    ready(&mut session, std::slice::from_ref(&current)).await;
    assert!(!old.is_current());
    disk.put(&old, Arc::from(b"late".as_slice())).await.unwrap();
    let mut store = CacheStore::open(&paths, CachePolicy::default()).unwrap();
    assert_eq!(
        store
            .get(CacheKey::Thumbnail {
                post: &current.id,
                preview_url: "new"
            })
            .unwrap(),
        Some(b"new".to_vec())
    );
    assert_eq!(
        store
            .get(CacheKey::Thumbnail {
                post: &current.id,
                preview_url: "old"
            })
            .unwrap(),
        None
    );
}
