use std::sync::Arc;

use async_trait::async_trait;
use booru_core::{
    DownloadControl, DownloadDate, DownloadDestination, DownloadError, DownloadPlanError,
    DownloadStore, DownloadStoreError, Original, OriginalError, Post, PostId, QueueDownloadStore,
    SavedFile,
};
use tokio::{sync::Mutex, task};

use crate::{
    AppPaths, FileStore, FileStoreError, MetadataStore, StorageError, files::valid_extension,
};

/// Current calendar date in the system timezone. Pass this function as the queue clock.
pub fn local_download_date() -> Result<DownloadDate, DownloadPlanError> {
    let date = time::OffsetDateTime::now_local()
        .map_err(|_| DownloadPlanError::LocalDateUnavailable)?
        .date();
    let year = u16::try_from(date.year()).map_err(|_| DownloadPlanError::LocalDateUnavailable)?;
    DownloadDate::new(year, date.month().into(), date.day())
}

enum Metadata {
    Deferred(AppPaths),
    Open(MetadataStore),
}

impl Metadata {
    fn save(&mut self, post: &Post, file: Option<&SavedFile>) -> Result<(), StorageError> {
        let store = match self {
            Self::Open(store) => store,
            Self::Deferred(paths) => {
                *self = Self::Open(MetadataStore::open(paths)?);
                let Self::Open(store) = self else {
                    unreachable!()
                };
                store
            }
        };
        match file {
            Some(file) => store.record_local_media(post, file),
            None => store.save_post(post),
        }
    }
}

/// File publication and transactional post metadata for downloads.
pub struct DiskDownloadStore {
    files: FileStore,
    metadata: Arc<Mutex<Metadata>>,
}

impl DiskDownloadStore {
    /// Use the application directories, opening SQLite on the first metadata write.
    pub fn from_paths(paths: &AppPaths) -> Self {
        Self {
            files: FileStore::new(paths),
            metadata: Arc::new(Mutex::new(Metadata::Deferred(paths.clone()))),
        }
    }

    /// Use a different directory while sharing the same lazy metadata connection.
    pub fn with_files(&self, mut files: FileStore) -> Self {
        files.lease = self.files.lease.clone();
        Self {
            files,
            metadata: self.metadata.clone(),
        }
    }

    async fn write_metadata(
        &self,
        post: &Post,
        file: Option<SavedFile>,
    ) -> Result<(), DownloadStoreError> {
        let mut metadata = self.metadata.clone().lock_owned().await;
        let post = post.clone();
        task::spawn_blocking(move || metadata.save(&post, file.as_ref()))
            .await?
            .map_err(|error| error.issue().with_source(error))?;
        Ok(())
    }

    pub fn new(files: FileStore, metadata: MetadataStore) -> Self {
        Self {
            files,
            metadata: Arc::new(Mutex::new(Metadata::Open(metadata))),
        }
    }
}

impl From<FileStoreError> for DownloadError {
    fn from(error: FileStoreError) -> Self {
        Self::File(Box::new(error))
    }
}

async fn file_io<T: Send + 'static>(
    operation: impl FnOnce() -> Result<T, DownloadError> + Send + 'static,
) -> Result<T, DownloadError> {
    task::spawn_blocking(operation)
        .await
        .map_err(|error| DownloadError::File(Box::new(error)))?
}

#[async_trait]
impl DownloadStore for DiskDownloadStore {
    async fn save_original(
        &self,
        id: &PostId,
        original: Original,
    ) -> Result<SavedFile, DownloadError> {
        self.save_controlled(id, original, &DownloadControl::default())
            .await
    }

    async fn save_metadata(&self, post: &Post) -> Result<(), DownloadStoreError> {
        self.write_metadata(post, None).await
    }

    async fn save_download(&self, post: &Post, file: &SavedFile) -> Result<(), DownloadStoreError> {
        self.write_metadata(post, Some(file.clone())).await
    }
}

#[async_trait]
impl QueueDownloadStore for DiskDownloadStore {
    async fn for_destination(
        &self,
        destination: &DownloadDestination,
    ) -> Result<Arc<dyn QueueDownloadStore>, DownloadError> {
        let destination = destination.clone();
        let files = file_io(move || {
            let system = destination.uses_system_pictures();
            FileStore::for_destination(destination)
                .map_err(|error| preparation_error(error, system))
        })
        .await?;
        Ok(Arc::new(self.with_files(files)))
    }

    async fn validate_destination(&self) -> Result<(), DownloadError> {
        let files = self.files.clone();
        file_io(move || Ok(files.validate_destination()?)).await
    }

    async fn save_controlled(
        &self,
        id: &PostId,
        original: Original,
        control: &DownloadControl,
    ) -> Result<SavedFile, DownloadError> {
        let Original {
            extension,
            mut body,
        } = original;
        let files = self.files.clone();
        let id = id.clone();
        let total = body.content_length();
        control.progress(0, total);
        let mut chunk = loop {
            let chunk = control
                .read(body.next_chunk())
                .await?
                .ok_or(OriginalError::Empty)?;
            if !chunk.is_empty() {
                break chunk;
            }
        };
        let mut file = file_io(move || {
            Ok(files.begin(&id, extension.as_deref().filter(|e| valid_extension(e)))?)
        })
        .await?;
        loop {
            // Await each write before requesting more data.
            file = file_io(move || {
                file.append(chunk.as_slice())?;
                Ok(file)
            })
            .await?;
            control.progress(file.bytes_written(), total);
            match control.read(body.next_chunk()).await {
                Ok(Some(next)) => chunk = next,
                Ok(None) => {
                    let control = control.clone();
                    return file_io(move || {
                        control.begin_publication()?;
                        Ok(file.publish()?)
                    })
                    .await;
                }
                Err(error) => {
                    file_io(move || {
                        drop(file);
                        Ok(())
                    })
                    .await?;
                    return Err(error);
                }
            }
        }
    }
}

fn preparation_error(error: FileStoreError, system: bool) -> DownloadError {
    use std::io::ErrorKind;
    if system
        && let FileStoreError::Io { source, .. } = &error
        && matches!(
            source.kind(),
            ErrorKind::NotFound
                | ErrorKind::NotADirectory
                | ErrorKind::PermissionDenied
                | ErrorKind::ReadOnlyFilesystem
        )
    {
        return DownloadPlanError::DirectoryRequired.into();
    }
    error.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::ErrorKind, path::PathBuf};

    #[test]
    fn read_only_system_pictures_requests_manual_selection() {
        let read_only = || FileStoreError::Io {
            path: PathBuf::from("pictures"),
            source: ErrorKind::ReadOnlyFilesystem.into(),
        };
        assert!(matches!(
            preparation_error(read_only(), true),
            DownloadError::Plan(DownloadPlanError::DirectoryRequired)
        ));
        assert!(matches!(
            preparation_error(read_only(), false),
            DownloadError::File(_)
        ));
    }
}
