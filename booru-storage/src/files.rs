use crate::AppPaths;
use booru_core::{PostId, SavedFile};
use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;
use tempfile::NamedTempFile;
use thiserror::Error;

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum FileStoreError {
    #[error("expected 1 to 10 ASCII letters or digits in the file extension")]
    InvalidExtension,
    #[error("could not save download at {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("all download names for {path} are occupied")]
    NamesExhausted { path: PathBuf },
}

#[derive(Debug, Clone)]
pub struct FileStore {
    directory: PathBuf,
}

impl FileStore {
    pub fn new(paths: &AppPaths) -> Self {
        Self::in_directory(paths.downloads_dir())
    }

    /// Select a download directory. It is created on the first save.
    pub fn in_directory(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
        }
    }

    /// Publish the complete stream under the first available name for this post.
    /// An absent extension defaults to `bin`. An explicit extension must contain
    /// 1 to 10 ASCII letters or digits.
    pub fn save(
        &self,
        id: &PostId,
        extension: Option<&str>,
        source: impl Read,
    ) -> Result<SavedFile, FileStoreError> {
        let mut pending = self.begin(id, extension)?;
        pending.append(source)?;
        pending.publish()
    }

    pub(crate) fn begin(
        &self,
        id: &PostId,
        extension: Option<&str>,
    ) -> Result<PendingFile, FileStoreError> {
        let extension = extension.unwrap_or("bin");
        if !valid_extension(extension) {
            return Err(FileStoreError::InvalidExtension);
        }
        let extension = extension.to_ascii_lowercase();
        let stem = format!("post-{}-{}", id.site, id.number);
        let base_path = self.directory.join(format!("{stem}.{extension}"));
        let directory_error = |source| FileStoreError::Io {
            path: self.directory.clone(),
            source,
        };
        fs::create_dir_all(&self.directory).map_err(directory_error)?;
        #[cfg(unix)]
        let (temp, staging) = {
            use std::os::unix::fs::PermissionsExt;

            // Keep partial bytes private while the file inherits ordinary creation
            // permissions (umask/default ACL). Stage on the destination filesystem.
            let staging = tempfile::Builder::new()
                .prefix(".partial-")
                .permissions(fs::Permissions::from_mode(0o700))
                .tempdir_in(&self.directory)
                .map_err(directory_error)?;
            let temp = tempfile::Builder::new()
                .permissions(fs::Permissions::from_mode(0o666))
                .tempfile_in(staging.path())
                .map_err(directory_error)?;
            (temp, staging)
        };
        #[cfg(not(unix))]
        let temp = NamedTempFile::new_in(&self.directory).map_err(directory_error)?;
        Ok(PendingFile {
            temp,
            #[cfg(unix)]
            _staging: staging,
            stem,
            base_path,
            extension,
            bytes_written: 0,
        })
    }
}

pub(crate) fn valid_extension(extension: &str) -> bool {
    (1..=10).contains(&extension.len()) && extension.bytes().all(|b| b.is_ascii_alphanumeric())
}

pub(crate) struct PendingFile {
    temp: NamedTempFile,
    // Drop after the file, including on cancellation and after all collision retries.
    #[cfg(unix)]
    _staging: tempfile::TempDir,
    stem: String,
    base_path: PathBuf,
    extension: String,
    bytes_written: u64,
}

impl PendingFile {
    pub(crate) fn bytes_written(&self) -> u64 {
        self.bytes_written
    }

    pub(crate) fn append(&mut self, mut source: impl Read) -> Result<(), FileStoreError> {
        self.bytes_written += io::copy(&mut source, self.temp.as_file_mut()).map_err(|source| {
            FileStoreError::Io {
                path: self.base_path.clone(),
                source,
            }
        })?;
        Ok(())
    }

    pub(crate) fn publish(self) -> Result<SavedFile, FileStoreError> {
        let Self {
            mut temp,
            stem,
            extension,
            base_path,
            bytes_written,
            ..
        } = self;
        for suffix in 0..=u64::MAX {
            let path = if suffix == 0 {
                base_path.clone()
            } else {
                base_path.with_file_name(format!("{stem} ({suffix}).{extension}"))
            };
            match temp.persist_noclobber(&path) {
                Ok(_) => {
                    return Ok(SavedFile {
                        path,
                        bytes_written,
                    });
                }
                Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => {
                    temp = e.file;
                }
                Err(e) => {
                    return Err(FileStoreError::Io {
                        path,
                        source: e.error,
                    });
                }
            }
        }
        Err(FileStoreError::NamesExhausted { path: base_path })
    }
}
