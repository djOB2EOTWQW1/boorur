use std::sync::Arc;

use async_trait::async_trait;
use booru_core::{
    DownloadError, DownloadStore, DownloadStoreError, Original, OriginalError, Post, PostId,
    SavedFile,
};
use tokio::{sync::Mutex, task};

use crate::{FileStore, FileStoreError, MetadataStore, files::valid_extension};

/// File publication and transactional post metadata for single-post downloads.
pub struct DiskDownloadStore {
    files: FileStore,
    metadata: Arc<Mutex<MetadataStore>>,
}

impl DiskDownloadStore {
    pub fn new(files: FileStore, metadata: MetadataStore) -> Self {
        Self {
            files,
            metadata: Arc::new(Mutex::new(metadata)),
        }
    }
}

async fn file_io<T: Send + 'static>(
    operation: impl FnOnce() -> Result<T, FileStoreError> + Send + 'static,
) -> Result<T, DownloadError> {
    task::spawn_blocking(operation)
        .await
        .map_err(|e| DownloadError::File(Box::new(e)))?
        .map_err(|e| DownloadError::File(Box::new(e)))
}

#[async_trait]
impl DownloadStore for DiskDownloadStore {
    async fn save_original(
        &self,
        id: &PostId,
        original: Original,
    ) -> Result<SavedFile, DownloadError> {
        let Original {
            extension,
            mut body,
        } = original;
        let files = self.files.clone();
        let id = id.clone();
        let mut chunk = loop {
            let chunk = body.next_chunk().await?.ok_or(OriginalError::Empty)?;
            if !chunk.is_empty() {
                break chunk;
            }
        };
        let mut file =
            file_io(move || files.begin(&id, extension.as_deref().filter(|e| valid_extension(e))))
                .await?;
        loop {
            // Await each write before requesting more data.
            file = file_io(move || {
                file.append(chunk.as_slice())?;
                Ok(file)
            })
            .await?;
            match body.next_chunk().await {
                Ok(Some(next)) => chunk = next,
                Ok(None) => return file_io(move || file.publish()).await,
                Err(error) => {
                    file_io(move || {
                        drop(file);
                        Ok(())
                    })
                    .await?;
                    return Err(error.into());
                }
            }
        }
    }

    async fn save_metadata(&self, post: &Post) -> Result<(), DownloadStoreError> {
        let mut metadata = self.metadata.clone().lock_owned().await;
        let post = post.clone();
        task::spawn_blocking(move || metadata.save_post(&post)).await??;
        Ok(())
    }
}
