use super::dto::{Error, Reply, Result};
use booru_core::SavedFile;
#[cfg(not(any(target_os = "linux", windows)))]
use std::ffi::OsStr;
#[cfg(any(target_os = "linux", windows))]
use std::{ffi::OsStr, fs, io::Read, path::Path};

#[cfg(windows)]
mod windows;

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
    return launch(verified(saved)?.as_os_str());
    #[cfg(windows)]
    return windows::open_saved(saved);
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = saved;
        Err(Error::OpenFailed)
    }
}

pub(super) fn launch(target: &OsStr) -> Result<Reply> {
    #[cfg(target_os = "linux")]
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
    #[cfg(not(target_os = "linux"))]
    let _ = target;
    Err(Error::OpenFailed)
}

pub(super) fn page(url: &str) -> Result<Reply> {
    #[cfg(any(test, feature = "bridge-offline"))]
    {
        let _ = url;
        Err(Error::Unavailable)
    }
    #[cfg(not(any(test, feature = "bridge-offline")))]
    launch(url.as_ref())
}
