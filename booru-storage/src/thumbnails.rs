use std::sync::Arc;

use async_trait::async_trait;
use booru_core::{ThumbnailCache, ThumbnailCacheError, ThumbnailRequest};
use tokio::{sync::Mutex, task};

use crate::{CacheKey, CacheStore};

/// Async access to a single open cache. Only the owner of the connection enters
/// the blocking pool. Dropping a queued operation removes it from the mutex queue.
pub struct DiskThumbnailCache {
    store: Arc<Mutex<CacheStore>>,
}

impl DiskThumbnailCache {
    pub fn new(store: CacheStore) -> Self {
        Self {
            store: Arc::new(Mutex::new(store)),
        }
    }
}

#[async_trait]
impl ThumbnailCache for DiskThumbnailCache {
    async fn get(
        &self,
        request: &ThumbnailRequest,
    ) -> Result<Option<Vec<u8>>, ThumbnailCacheError> {
        let mut store = self.store.clone().lock_owned().await;
        let request = request.clone();
        task::spawn_blocking(move || {
            if !request.is_current() {
                return Ok(None);
            }
            store
                .get(CacheKey::Thumbnail {
                    post: request.post(),
                    preview_url: request.preview_url(),
                })
                .map_err(|e| ThumbnailCacheError::Read(e.to_string()))
        })
        .await
        .map_err(|e| ThumbnailCacheError::Read(e.to_string()))?
    }

    async fn put(
        &self,
        request: &ThumbnailRequest,
        bytes: Arc<[u8]>,
    ) -> Result<(), ThumbnailCacheError> {
        let mut store = self.store.clone().lock_owned().await;
        let request = request.clone();
        task::spawn_blocking(move || {
            if !request.is_current() {
                return Ok(());
            }
            store
                .put_thumbnail(request.post(), request.preview_url(), &bytes)
                .map_err(|e| ThumbnailCacheError::Write(e.to_string()))
        })
        .await
        .map_err(|e| ThumbnailCacheError::Write(e.to_string()))?
    }
}
