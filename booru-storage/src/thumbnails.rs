use std::sync::Arc;

use async_trait::async_trait;
use booru_core::{ThumbnailCache, ThumbnailCacheError, ThumbnailRequest};
use tokio::{sync::Mutex, task};

use crate::{CacheKey, CacheStore};

/// Async access to a single open cache. Only the owner of the connection enters
/// the blocking pool. Dropping a queued operation removes it from the mutex queue.
#[derive(Clone)]
pub struct DiskThumbnailCache {
    store: Arc<Mutex<CacheStore>>,
}

impl DiskThumbnailCache {
    /// Run only from a blocking worker, outside of the application state lock.
    pub fn maintain<T>(&self, action: impl FnOnce(&mut CacheStore) -> T) -> T {
        action(&mut self.store.blocking_lock())
    }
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
                .map_err(|e| ThumbnailCacheError::Read(e.issue()))
        })
        .await
        .map_err(|_| ThumbnailCacheError::Read(booru_core::StoreIssue::Other))?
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
                .put_current_thumbnail(&request, &bytes)
                .map_err(|e| ThumbnailCacheError::Write(e.issue()))
        })
        .await
        .map_err(|_| ThumbnailCacheError::Write(booru_core::StoreIssue::Other))?
    }
}
