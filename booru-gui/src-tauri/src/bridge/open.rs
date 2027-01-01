use super::dto::{Error, Reply, Result};
use booru_core::{PostId, SavedFile};
use std::path::Path;
#[cfg(any(target_os = "linux", windows))]
use std::{ffi::OsStr, fs, io::Read};

#[cfg(windows)]
mod windows;

pub(super) enum Page {
    Danbooru(u64),
    Yandere(u64),
    Gelbooru(u64),
    Github,
    Issue,
}

impl Page {
    pub(super) fn post(id: &PostId) -> Result<Self> {
        Ok(match id.site.as_str() {
            "danbooru" => Self::Danbooru(id.number),
            "yande.re" => Self::Yandere(id.number),
            "gelbooru" => Self::Gelbooru(id.number),
            _ => return Err(Error::UnknownSite),
        })
    }

    pub(super) fn url(&self) -> String {
        match self {
            Self::Danbooru(id) => format!("https://danbooru.donmai.us/posts/{id}"),
            Self::Yandere(id) => format!("https://yande.re/post/show/{id}"),
            Self::Gelbooru(id) => {
                format!("https://gelbooru.com/index.php?page=post&s=view&id={id}")
            }
            Self::Github => "https://github.com/djOB2EOTWQW1/boorur".into(),
            Self::Issue => "https://github.com/djOB2EOTWQW1/boorur/issues/new".into(),
        }
    }
}

#[cfg(target_os = "linux")]
fn checked_linux(path: &Path, matches: impl FnOnce(&fs::File) -> Result<bool>) -> Result<fs::File> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};

    let metadata = fs::symlink_metadata(path).map_err(|_| Error::FileChanged)?;
    if !path.is_absolute() || !metadata.is_file() {
        return Err(Error::FileChanged);
    }
    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| Error::FileChanged)?;
    let opened = file.metadata().map_err(|_| Error::FileChanged)?;
    if (opened.dev(), opened.ino()) != (metadata.dev(), metadata.ino()) || !matches(&file)? {
        return Err(Error::FileChanged);
    }
    if opened.permissions().mode() & 0o111 != 0 {
        return Err(Error::UnsupportedImage);
    }
    verify_format(&mut file, path)?;
    Ok(file)
}

#[cfg(target_os = "linux")]
pub(super) fn verified(saved: &SavedFile) -> Result<fs::File> {
    use std::os::unix::fs::MetadataExt;
    let identity = |m: &fs::Metadata| (m.dev(), m.ino(), m.ctime(), m.ctime_nsec());
    checked_linux(&saved.path, |file| {
        let metadata = file.metadata().map_err(|_| Error::FileChanged)?;
        Ok(metadata.len() == saved.bytes_written
            && saved
                .published_identity
                .as_deref()
                .is_some_and(|expected| identity(expected) == identity(&metadata)))
    })
}

pub(super) fn inspect_local(path: &Path) -> Result<booru_storage::LocalMediaFile> {
    #[cfg(target_os = "linux")]
    {
        let _regular =
            booru_storage::open_local_media_file(path).map_err(|_| Error::FileChanged)?;
        checked_linux(path, |_| Ok(true)).and_then(|file| {
            booru_storage::LocalMediaFile::capture(path.to_owned(), &file)
                .map_err(|_| Error::FileChanged)
        })
    }
    #[cfg(windows)]
    return windows::inspect_local(path);
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = path;
        Err(Error::Unavailable)
    }
}

pub(super) fn local_file(entry: &booru_storage::LocalMediaFile, launch: bool) -> Result<Reply> {
    #[cfg(target_os = "linux")]
    {
        let _regular = entry.open_matching().map_err(|_| Error::FileChanged)?;
        let _file = checked_linux(&entry.path, |file| {
            entry.matches(file).map_err(|_| Error::FileChanged)
        })?;
        if launch {
            return gio_open(entry.path.as_os_str());
        }
        Ok(Reply::Done)
    }
    #[cfg(windows)]
    return windows::local_file(entry, launch);
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = (entry, launch);
        Err(Error::Unavailable)
    }
}

#[cfg(any(target_os = "linux", windows))]
fn verify_format(file: &mut fs::File, path: &Path) -> Result<()> {
    let mut header = Vec::new();
    file.by_ref()
        .take(8192)
        .read_to_end(&mut header)
        .map_err(|_| Error::FileChanged)?;
    let ext = path
        .extension()
        .and_then(OsStr::to_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    let kind = infer::get(&header).ok_or(Error::UnsupportedImage)?;
    if !matches!(
        (kind.mime_type(), ext.as_str()),
        ("image/jpeg", "jpg" | "jpeg")
            | ("image/png", "png")
            | ("image/webp", "webp")
            | ("image/gif", "gif")
            | ("image/avif", "avif")
            | ("video/mp4", "mp4")
            | ("video/webm", "webm")
    ) {
        return Err(Error::UnsupportedImage);
    }
    Ok(())
}

pub(super) fn saved_file(saved: &SavedFile) -> Result<Reply> {
    #[cfg(target_os = "linux")]
    {
        let _file = verified(saved)?;
        return gio_open(saved.path.as_os_str());
    }
    #[cfg(windows)]
    return windows::open_saved(saved);
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = saved;
        Err(Error::OpenFailed)
    }
}

#[cfg(target_os = "linux")]
fn gio_open(target: &OsStr) -> Result<Reply> {
    if std::process::Command::new("/usr/bin/gio")
        .arg("open")
        .arg(target)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
    {
        return Ok(Reply::Done);
    }
    Err(Error::OpenFailed)
}

pub(super) fn page(page: Page) -> Result<Reply> {
    #[cfg(any(test, feature = "bridge-offline"))]
    {
        let _ = page;
        Err(Error::Unavailable)
    }
    #[cfg(all(target_os = "linux", not(any(test, feature = "bridge-offline"))))]
    return gio_open(page.url().as_ref());
    #[cfg(all(windows, not(any(test, feature = "bridge-offline"))))]
    return windows::open_page(&page.url());
    #[cfg(not(any(test, feature = "bridge-offline", target_os = "linux", windows)))]
    {
        let _ = page;
        Err(Error::OpenFailed)
    }
}

pub(super) fn folder(path: &Path) -> Result<Reply> {
    folder_with(path, |path| {
        #[cfg(target_os = "linux")]
        return gio_open(path.as_os_str());
        #[cfg(windows)]
        return windows::open_folder(path);
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            let _ = path;
            Err(Error::OpenFailed)
        }
    })
}

pub(super) fn folder_with(
    path: &Path,
    launch: impl FnOnce(&Path) -> Result<Reply>,
) -> Result<Reply> {
    if !path.is_absolute() || !path.is_dir() {
        return Err(Error::InvalidFolder);
    }
    launch(path)
}
