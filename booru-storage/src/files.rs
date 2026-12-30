use crate::AppPaths;
use booru_core::{DownloadDestination, PostId, SavedFile};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;
use thiserror::Error;
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::FILE_ID_INFO;

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum FileStoreError {
    #[error("expected 1 to 10 ASCII letters or digits in the file extension")]
    InvalidExtension,
    #[error("could not save download at {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("download folder {path} is a link or has changed")]
    RedirectedDirectory { path: PathBuf },
    #[error("all download names for {path} are occupied")]
    NamesExhausted { path: PathBuf },
}

#[derive(Debug, Clone)]
pub struct FileStore {
    directory: PathBuf,
    destination: Option<DownloadDestination>,
    pub(crate) lease: Option<std::sync::Arc<std::fs::File>>,
}

impl FileStore {
    pub fn new(paths: &AppPaths) -> Self {
        Self {
            lease: paths.lease.clone(),
            ..Self::in_directory(paths.downloads_dir())
        }
    }

    /// Select a download directory. It is created on the first save.
    pub fn in_directory(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
            destination: None,
            lease: None,
        }
    }

    pub(crate) fn for_destination(
        destination: DownloadDestination,
    ) -> Result<Self, FileStoreError> {
        let directory = planned_directory(&destination, true)?;
        // Probe real write permissions before opening the media. Opening and publication
        // still check the destination because it can change after the probe.
        tempfile::Builder::new()
            .prefix(".partial-")
            .tempdir_in(&directory)
            .and_then(tempfile::TempDir::close)
            .map_err(|source| file_error(&directory, source))?;
        Ok(Self {
            directory,
            destination: Some(destination),
            lease: None,
        })
    }

    pub(crate) fn validate_destination(&self) -> Result<(), FileStoreError> {
        if let Some(destination) = &self.destination {
            verify_destination(destination, &self.directory)?;
        }
        Ok(())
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
        let stem = match &self.destination {
            Some(destination) => {
                self.validate_destination()?;
                destination.stem().to_owned()
            }
            None => format!("post-{}-{}", id.site, id.number),
        };
        let base_path = self.directory.join(format!("{stem}.{extension}"));
        let directory_error = |source| FileStoreError::Io {
            path: self.directory.clone(),
            source,
        };
        if self.destination.is_none() {
            fs::create_dir_all(&self.directory).map_err(directory_error)?;
        }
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
        #[cfg(windows)]
        let temp = {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::{
                FILE_ATTRIBUTE_TEMPORARY, FILE_SHARE_DELETE, FILE_SHARE_READ,
            };

            tempfile::Builder::new()
                .make_in(&self.directory, |path| {
                    fs::OpenOptions::new()
                        .read(true)
                        .write(true)
                        .create_new(true)
                        // Keep other writers out while allowing the publication rename.
                        .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
                        .custom_flags(FILE_ATTRIBUTE_TEMPORARY)
                        .open(path)
                })
                .map_err(directory_error)?
        };
        #[cfg(not(any(unix, windows)))]
        let temp = NamedTempFile::new_in(&self.directory).map_err(directory_error)?;
        Ok(PendingFile {
            temp,
            _lease: self.lease.clone(),
            #[cfg(unix)]
            _staging: staging,
            stem,
            base_path,
            extension,
            bytes_written: 0,
            destination: self.destination.clone(),
        })
    }
}

fn file_error(path: &Path, source: io::Error) -> FileStoreError {
    FileStoreError::Io {
        path: path.to_owned(),
        source,
    }
}

fn verify_destination(
    destination: &DownloadDestination,
    directory: &Path,
) -> Result<(), FileStoreError> {
    if planned_directory(destination, false)? != directory {
        return Err(FileStoreError::RedirectedDirectory {
            path: directory.to_owned(),
        });
    }
    Ok(())
}

fn planned_directory(
    destination: &DownloadDestination,
    create: bool,
) -> Result<PathBuf, FileStoreError> {
    let base = destination
        .base()
        .canonicalize()
        .map_err(|source| file_error(destination.base(), source))?;
    if !base.is_dir() {
        return Err(file_error(&base, io::ErrorKind::NotADirectory.into()));
    }
    let mut directory = base;
    for component in destination.folders().components() {
        directory.push(component);
        if create
            && let Err(source) = fs::create_dir(&directory)
            && source.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(file_error(&directory, source));
        }
        let info =
            fs::symlink_metadata(&directory).map_err(|source| file_error(&directory, source))?;
        if info.file_type().is_symlink()
            || directory
                .canonicalize()
                .map_err(|source| file_error(&directory, source))?
                != directory
        {
            return Err(FileStoreError::RedirectedDirectory { path: directory });
        }
        if !info.is_dir() {
            return Err(file_error(&directory, io::ErrorKind::NotADirectory.into()));
        }
    }
    Ok(directory)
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
    destination: Option<DownloadDestination>,
    _lease: Option<std::sync::Arc<std::fs::File>>,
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
        if let Some(destination) = &self.destination {
            verify_destination(
                destination,
                self.base_path.parent().expect("download has a directory"),
            )?;
        }
        let Self {
            mut temp,
            stem,
            extension,
            base_path,
            bytes_written,
            ..
        } = self;
        // Publication moves the temporary file within its directory. Capture its
        // volume and file ID before the move while the handle's name still exists.
        #[cfg(windows)]
        let file_id = windows_file_id(temp.as_file()).ok();
        for suffix in 0..=u64::MAX {
            let path = if suffix == 0 {
                base_path.clone()
            } else {
                base_path.with_file_name(format!("{stem} ({suffix}).{extension}"))
            };
            match temp.persist_noclobber(&path) {
                Ok(file) => {
                    #[cfg(not(windows))]
                    let identity = file.metadata().ok();
                    #[cfg(windows)]
                    let identity = file_id.and_then(|id| {
                        // Windows can defer the writer's implicit update until
                        // close. Set the final write time before recording it.
                        file.set_modified(std::time::SystemTime::now()).ok()?;
                        windows_file_snapshot(&file, id).ok()
                    });
                    return Ok(SavedFile {
                        path,
                        bytes_written,
                        published_identity: identity.map(std::sync::Arc::new),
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

#[cfg(windows)]
/// Read the identity and change times of an open Windows file.
pub fn windows_file_identity(file: &fs::File) -> io::Result<booru_core::PublishedFileIdentity> {
    windows_file_snapshot(file, windows_file_id(file)?)
}

#[cfg(windows)]
fn windows_file_id(file: &fs::File) -> io::Result<FILE_ID_INFO> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{FileIdInfo, GetFileInformationByHandleEx};

    let mut id = FILE_ID_INFO::default();
    // The buffer matches the information class and File owns the handle.
    unsafe {
        if GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            std::ptr::from_mut(&mut id).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    if id.FileId.Identifier == [0; 16] {
        return Err(io::ErrorKind::Unsupported.into());
    }
    Ok(id)
}

#[cfg(windows)]
fn windows_file_snapshot(
    file: &fs::File,
    id: FILE_ID_INFO,
) -> io::Result<booru_core::PublishedFileIdentity> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_BASIC_INFO, FileBasicInfo, GetFileInformationByHandleEx,
    };

    let mut info = FILE_BASIC_INFO::default();
    // The buffer matches the information class and File owns the handle.
    unsafe {
        if GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileBasicInfo,
            std::ptr::from_mut(&mut info).cast(),
            size_of::<FILE_BASIC_INFO>() as u32,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    if info.LastWriteTime <= 0 || info.ChangeTime <= 0 {
        return Err(io::ErrorKind::Unsupported.into());
    }
    Ok(booru_core::PublishedFileIdentity {
        volume_serial: id.VolumeSerialNumber,
        file_id: id.FileId.Identifier,
        last_write_time: info.LastWriteTime,
        change_time: info.ChangeTime,
    })
}
