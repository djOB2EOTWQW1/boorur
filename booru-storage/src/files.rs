use crate::AppPaths;
use booru_core::PostId;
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

#[derive(Debug, PartialEq, Eq)]
pub struct SavedFile {
    pub path: PathBuf,
    pub bytes_written: u64,
}

#[derive(Debug)]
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
        mut source: impl Read,
    ) -> Result<SavedFile, FileStoreError> {
        let extension = extension.unwrap_or("bin");
        if !(1..=10).contains(&extension.len())
            || !extension.bytes().all(|b| b.is_ascii_alphanumeric())
        {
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
        let mut temp = NamedTempFile::new_in(&self.directory).map_err(directory_error)?;
        let bytes_written =
            io::copy(&mut source, temp.as_file_mut()).map_err(|source| FileStoreError::Io {
                path: base_path.clone(),
                source,
            })?;

        for suffix in 0..=u64::MAX {
            let path = if suffix == 0 {
                base_path.clone()
            } else {
                self.directory
                    .join(format!("{stem} ({suffix}).{extension}"))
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
