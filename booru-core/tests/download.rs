use async_trait::async_trait;
use booru_core::{
    DownloadError, DownloadStore, DownloadStoreError, DownloadUnavailable, Original, OriginalError,
    OriginalSource, Post, PostId, Rating, SavedFile, SiteId, download_post,
};

struct UnexpectedCall;

#[async_trait]
impl OriginalSource for UnexpectedCall {
    async fn open(&self, _: &str) -> Result<Original, OriginalError> {
        panic!("source called without an original URL")
    }
}

#[async_trait]
impl DownloadStore for UnexpectedCall {
    async fn save_original(&self, _: &PostId, _: Original) -> Result<SavedFile, DownloadError> {
        panic!("file storage called without an original URL")
    }
    async fn save_metadata(&self, _: &Post) -> Result<(), DownloadStoreError> {
        panic!("metadata storage called without an original URL")
    }
}

#[tokio::test]
async fn missing_original_stops_before_all_io_even_with_a_preview() {
    let post = Post::new(
        PostId {
            site: SiteId::new("one").unwrap(),
            number: 2,
        },
        vec![],
        Rating::General,
        Some("https://example.test/preview".into()),
        None,
    );
    assert!(matches!(
        download_post(&post, &UnexpectedCall, &UnexpectedCall).await,
        Err(DownloadError::Unavailable(
            DownloadUnavailable::MissingOriginalUrl
        ))
    ));
}
