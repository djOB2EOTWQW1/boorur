use std::{error::Error, future::Future, path::PathBuf, sync::Arc, time::Duration};

use async_trait::async_trait;
use thiserror::Error;
use tokio::sync::watch;

use crate::{DownloadDestination, DownloadPlanError, DownloadUnavailable, Post, PostId};

#[cfg(not(windows))]
pub type PublishedFileIdentity = std::fs::Metadata;

#[cfg(windows)]
#[derive(Debug, PartialEq, Eq)]
pub struct PublishedFileIdentity {
    pub volume_serial: u64,
    pub file_id: [u8; 16],
    pub last_write_time: i64,
    pub change_time: i64,
}

#[derive(Debug, Clone)]
pub struct SavedFile {
    pub path: PathBuf,
    pub bytes_written: u64,
    /// Snapshot from the published handle, for platform-specific opener checks only.
    pub published_identity: Option<Arc<PublishedFileIdentity>>,
}

// Preserve value equality for download results. Never use equality to authorize opening.
impl PartialEq for SavedFile {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path && self.bytes_written == other.bytes_written
    }
}
impl Eq for SavedFile {}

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
    #[error("original request returned HTTP {status} with Retry-After {retry_after:?}")]
    RetryAfter { status: u16, retry_after: Duration },
    #[error("original connection or transfer interrupted: {0}")]
    Transport(crate::TransportKind),
    #[error("original request failed")]
    Request,
    #[error("invalid original: {0}")]
    InvalidResponse(crate::ResponseIssue),
    #[error("original body is empty")]
    Empty,
}

pub type DownloadStoreError = Box<dyn Error + Send + Sync>;

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum DownloadError {
    #[error("download cancelled")]
    Cancelled,
    #[error(transparent)]
    Unavailable(#[from] DownloadUnavailable),
    #[error(transparent)]
    Original(#[from] OriginalError),
    #[error(transparent)]
    Plan(#[from] DownloadPlanError),
    #[error("could not save original: {}", crate::StoreIssue::from_source(.0.as_ref()))]
    File(#[source] DownloadStoreError),
    #[error("original saved, but metadata failed: {}", crate::StoreIssue::from_source(.source.as_ref()))]
    Metadata {
        file: SavedFile,
        #[source]
        source: DownloadStoreError,
    },
}

#[async_trait]
pub trait OriginalBody: Send {
    fn content_type(&self) -> Option<&str> {
        None
    }
    /// Size of the complete body, when known before reading.
    fn content_length(&self) -> Option<u64> {
        None
    }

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

    /// Register the actual publication. Stores without a catalog retain their
    /// existing post-only behavior.
    async fn save_download(
        &self,
        post: &Post,
        _file: &SavedFile,
    ) -> Result<(), DownloadStoreError> {
        self.save_metadata(post).await
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TransferPhase {
    Reading,
    Cancelled,
    Publishing,
}

/// Coordinates a single attempt. Publication and cancellation claim the same gate.
#[derive(Clone)]
pub struct DownloadControl {
    phase: watch::Sender<TransferPhase>,
    report: Arc<dyn Fn(u64, Option<u64>) + Send + Sync>,
}

impl Default for DownloadControl {
    fn default() -> Self {
        Self::new(|_, _| {})
    }
}

impl DownloadControl {
    pub(crate) fn new(report: impl Fn(u64, Option<u64>) + Send + Sync + 'static) -> Self {
        Self {
            phase: watch::Sender::new(TransferPhase::Reading),
            report: Arc::new(report),
        }
    }

    fn claim(&self, desired: TransferPhase) -> bool {
        self.phase.send_if_modified(|phase| {
            if *phase != TransferPhase::Reading {
                return false;
            }
            *phase = desired;
            true
        })
    }

    pub(crate) fn cancel(&self) -> bool {
        self.claim(TransferPhase::Cancelled)
    }

    /// Call immediately before committing a complete file. Once claimed, finish publication and metadata.
    pub fn begin_publication(&self) -> Result<(), DownloadError> {
        self.claim(TransferPhase::Publishing)
            .then_some(())
            .ok_or(DownloadError::Cancelled)
    }

    /// Drop an outstanding network future on cancellation. Disk operations must drain separately.
    pub async fn read<T>(
        &self,
        read: impl Future<Output = Result<T, OriginalError>>,
    ) -> Result<T, DownloadError> {
        let mut phase = self.phase.subscribe();
        tokio::select! {
            biased;
            _ = phase.wait_for(|p| *p == TransferPhase::Cancelled) => Err(DownloadError::Cancelled),
            result = read => Ok(result?),
        }
    }

    pub fn progress(&self, bytes_written: u64, total_bytes: Option<u64>) {
        (self.report)(bytes_written, total_bytes);
    }
}

/// Storage for queued attempts. Report completed writes, drain them on cancellation,
/// and claim publication before making the final name visible.
#[async_trait]
pub trait QueueDownloadStore: DownloadStore {
    /// Prepare a store bound to a resolved directory and filename before opening the media.
    async fn for_destination(
        &self,
        _destination: &DownloadDestination,
    ) -> Result<Arc<dyn QueueDownloadStore>, DownloadError> {
        Err(DownloadPlanError::UnsupportedDestination.into())
    }

    /// Check that a previously prepared destination still resolves to the same directory.
    async fn validate_destination(&self) -> Result<(), DownloadError> {
        Ok(())
    }

    async fn save_controlled(
        &self,
        id: &PostId,
        original: Original,
        control: &DownloadControl,
    ) -> Result<SavedFile, DownloadError>;
}

/// Download a selected search result. Metadata failure leaves the complete file available.
pub async fn download_post(
    post: &Post,
    source: &dyn OriginalSource,
    store: &dyn DownloadStore,
) -> Result<DownloadedPost, DownloadError> {
    download_with_privacy(post, source, store, crate::Privacy::Normal).await
}

pub(crate) async fn download_with_privacy(
    post: &Post,
    source: &dyn OriginalSource,
    store: &dyn DownloadStore,
    privacy: crate::Privacy,
) -> Result<DownloadedPost, DownloadError> {
    let original = source.open(post.download_url()?).await?;
    let file = store.save_original(&post.id, original).await?;
    finish_download(post, store, file, privacy).await
}

pub(crate) async fn finish_download(
    post: &Post,
    store: &dyn DownloadStore,
    file: SavedFile,
    privacy: crate::Privacy,
) -> Result<DownloadedPost, DownloadError> {
    if privacy != crate::Privacy::Private
        && let Err(source) = store.save_download(post, &file).await
    {
        return Err(DownloadError::Metadata { file, source });
    }
    Ok(DownloadedPost {
        id: post.id.clone(),
        file,
    })
}
