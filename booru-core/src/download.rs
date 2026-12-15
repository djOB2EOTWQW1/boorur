use std::{error::Error, path::PathBuf};

use async_trait::async_trait;
use thiserror::Error;

use crate::{DownloadUnavailable, Post, PostId};

#[derive(Debug, PartialEq, Eq)]
pub struct SavedFile {
    pub path: PathBuf,
    pub bytes_written: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub struct DownloadedPost {
    pub id: PostId,
    pub file: SavedFile,
}

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum OriginalError {
    #[error("invalid original URL")]
    InvalidUrl,
    #[error("original request returned HTTP {0}")]
    HttpStatus(u16),
    #[error("original transfer failed: {0}")]
    Transport(String),
    #[error("original body is empty")]
    Empty,
}

pub type DownloadStoreError = Box<dyn Error + Send + Sync>;

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum DownloadError {
    #[error(transparent)]
    Unavailable(#[from] DownloadUnavailable),
    #[error(transparent)]
    Original(#[from] OriginalError),
    #[error("could not save original: {0}")]
    File(#[source] DownloadStoreError),
    #[error("original saved at {path}, but metadata failed: {source}", path = .file.path.display())]
    Metadata {
        file: SavedFile,
        #[source]
        source: DownloadStoreError,
    },
}

#[async_trait]
pub trait OriginalBody: Send {
    /// None acknowledges a complete transfer. A truncated transfer returns an error.
    async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, OriginalError>;
}

pub struct Original {
    /// Candidate extension from the requested URL. The file store validates it.
    pub extension: Option<String>,
    pub body: Box<dyn OriginalBody>,
}

#[async_trait]
pub trait OriginalSource: Send + Sync {
    async fn open(&self, url: &str) -> Result<Original, OriginalError>;
}

#[async_trait]
pub trait DownloadStore: Send + Sync {
    /// Publish only after a nonempty body reaches a clean end.
    async fn save_original(
        &self,
        id: &PostId,
        original: Original,
    ) -> Result<SavedFile, DownloadError>;
    /// Also used to retry just the metadata after a partial success.
    async fn save_metadata(&self, post: &Post) -> Result<(), DownloadStoreError>;
}

/// Download a selected search result. Metadata failure leaves the complete file available.
pub async fn download_post(
    post: &Post,
    source: &dyn OriginalSource,
    store: &dyn DownloadStore,
) -> Result<DownloadedPost, DownloadError> {
    let original = source.open(post.download_url()?).await?;
    let file = store.save_original(&post.id, original).await?;
    if let Err(source) = store.save_metadata(post).await {
        return Err(DownloadError::Metadata { file, source });
    }
    Ok(DownloadedPost {
        id: post.id.clone(),
        file,
    })
}
