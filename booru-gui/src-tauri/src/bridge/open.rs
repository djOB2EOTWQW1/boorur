use super::dto::{Error, Reply, Result};
use booru_core::{PostId, SavedFile};
#[cfg(target_os = "linux")]
use std::ffi::OsStr;
use std::path::Path;
#[cfg(any(target_os = "linux", windows))]
use std::{fs, io::Read};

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
fn matches(saved: &SavedFile, metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    let identity = |m: &fs::Metadata| (m.dev(), m.ino(), m.ctime(), m.ctime_nsec());
    metadata.is_file()
        && metadata.len() == saved.bytes_written
        && saved
            .published_identity
            .as_deref()
            .is_some_and(|original| identity(original) == identity(metadata))
}

#[cfg(target_os = "linux")]
pub(super) fn verified(saved: &SavedFile) -> Result<&Path> {
    let path = &saved.path;
    let metadata = fs::symlink_metadata(path).map_err(|_| Error::FileChanged)?;
    if !path.is_absolute() || !matches(saved, &metadata) {
        return Err(Error::FileChanged);
    }
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 != 0 {
            return Err(Error::UnsupportedImage);
        }
    }
    let mut file = fs::File::open(path).map_err(|_| Error::FileChanged)?;
    if !matches(saved, &file.metadata().map_err(|_| Error::FileChanged)?) {
        return Err(Error::FileChanged);
    }
    verify_format(&mut file, path)?;
    Ok(path)
}

#[cfg(any(target_os = "linux", windows))]
fn verify_format(file: &mut fs::File, path: &Path) -> Result<()> {
    let mut header = Vec::new();
    file.by_ref()
        .take(8192)
        .read_to_end(&mut header)
        .map_err(|_| Error::FileChanged)?;
    let ext = path.extension().and_then(OsStr::to_str).unwrap_or_default();
    let kind = infer::get(&header).ok_or(Error::UnsupportedImage)?;
    if !matches!(
        (kind.mime_type(), ext),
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
    return gio_open(verified(saved)?.as_os_str());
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
