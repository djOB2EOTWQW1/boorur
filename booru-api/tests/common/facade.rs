use std::sync::Arc;

use async_trait::async_trait;
use booru_core::{
    AppFacade, DownloadControl, DownloadError, DownloadStore, DownloadStoreError, Original,
    OriginalError, OriginalSource, PageRequest, Post, PostId, Provider, QueueDownloadStore,
    SavedFile, SearchQuery, ThumbnailCache, ThumbnailCacheError, ThumbnailError, ThumbnailRequest,
    ThumbnailSource,
};

// Browsing a search page must be possible before a client requests any media.
struct UnusedMedia;

#[async_trait]
impl OriginalSource for UnusedMedia {
    async fn open(&self, _: &str) -> Result<Original, OriginalError> {
        unreachable!("search opened an original")
    }
}

#[async_trait]
impl DownloadStore for UnusedMedia {
    async fn save_original(&self, _: &PostId, _: Original) -> Result<SavedFile, DownloadError> {
        unreachable!("search saved a file")
    }
    async fn save_metadata(&self, _: &Post) -> Result<(), DownloadStoreError> {
        unreachable!("search saved metadata")
    }
}

#[async_trait]
impl QueueDownloadStore for UnusedMedia {
    async fn save_controlled(
        &self,
        _: &PostId,
        _: Original,
        _: &DownloadControl,
    ) -> Result<SavedFile, DownloadError> {
        unreachable!("search queued a download")
    }
}

#[async_trait]
impl ThumbnailSource for UnusedMedia {
    async fn fetch(&self, _: &str) -> Result<Vec<u8>, ThumbnailError> {
        unreachable!("search fetched a thumbnail")
    }
}
#[async_trait]
impl ThumbnailCache for UnusedMedia {
    async fn get(&self, _: &ThumbnailRequest) -> Result<Option<Vec<u8>>, ThumbnailCacheError> {
        unreachable!("search read the thumbnail cache")
    }
    async fn put(&self, _: &ThumbnailRequest, _: Arc<[u8]>) -> Result<(), ThumbnailCacheError> {
        unreachable!("search wrote the thumbnail cache")
    }
}

pub fn search_facade() -> AppFacade {
    let media = Arc::new(UnusedMedia);
    AppFacade::new(media.clone(), media.clone(), media.clone(), media)
}

pub async fn check_page(
    provider: impl Provider + 'static,
    query: &SearchQuery,
    page: PageRequest,
    ids: &[u64],
) {
    let site_id = provider.site_id().clone();
    let mut app = search_facade();
    let site = app.open_site(Arc::new(provider));
    let result = site.search(query, page).await.unwrap();
    let posts: Vec<_> = result.posts.iter().map(|p| &p.post().id).collect();
    assert!(posts.iter().all(|id| id.site == site_id));
    assert_eq!(posts.iter().map(|id| id.number).collect::<Vec<_>>(), ids);
    // The recorded pages have no explicit format, dimensions, size or categories.
    for selected in &result.posts {
        let post = selected.post();
        assert_eq!(post.media, booru_core::MediaMetadata::default());
        assert!(post.tags.iter().all(|tag| tag.category.is_none()));
    }
    assert!(result.skipped.is_empty());
    assert!(result.has_next);
    assert!(site.thumbnails().borrow().is_empty());
    assert!(app.downloads().borrow().is_empty());
}
