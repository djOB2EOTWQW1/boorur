use super::{Error, Reply, Result, SavedFile, verify_format};
use std::{
    ffi::{OsStr, OsString},
    fs::{File, OpenOptions},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Component, Components, Path, PathBuf, Prefix},
};
use windows_sys::{
    Win32::{
        Storage::FileSystem::{
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_SHARE_READ,
        },
        System::Com::{
            COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
        },
        UI::{
            Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::PCWSTR,
};

pub(super) fn open_saved(saved: &SavedFile) -> Result<Reply> {
    open_with(saved, |path| {
        launch(path.as_os_str(), windows_sys::w!("open"))
    })
}

#[cfg(not(any(test, feature = "bridge-offline")))]
pub(super) fn open_page(url: &str) -> Result<Reply> {
    launch(url.as_ref(), windows_sys::w!("open"))
}

pub(super) fn open_folder(path: &Path) -> Result<Reply> {
    let path = folder_shell_path(path)?;
    launch(path.as_os_str(), windows_sys::w!("explore"))
}

fn folder_shell_path(path: &Path) -> Result<PathBuf> {
    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return Err(Error::InvalidFolder);
    };
    let root = match prefix.kind() {
        Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => disk_root(drive),
        Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
            let mut root = OsString::from(r"\\");
            root.push(server);
            root.push("\\");
            root.push(share);
            root.push("\\");
            root.into()
        }
        _ => return Err(Error::InvalidFolder),
    };
    if components.next() != Some(Component::RootDir) {
        return Err(Error::InvalidFolder);
    }
    append_shell_components(root, components).ok_or(Error::InvalidFolder)
}

fn open_with(saved: &SavedFile, launch: impl FnOnce(&Path) -> Result<Reply>) -> Result<Reply> {
    let expected = saved
        .published_identity
        .as_deref()
        .ok_or(Error::FileChanged)?;
    with_checked_file(&saved.path, |file, path| {
        let metadata = file.metadata().map_err(|_| Error::FileChanged)?;
        if !metadata.is_file()
            || metadata.len() != saved.bytes_written
            || &booru_storage::windows_file_identity(file).map_err(|_| Error::FileChanged)?
                != expected
        {
            return Err(Error::FileChanged);
        }
        verify_format(file, path)?;
        launch(path)
    })
}

pub(super) fn inspect_local(path: &Path) -> Result<booru_storage::LocalMediaFile> {
    with_checked_file(path, |file, path| {
        verify_format(file, path)?;
        booru_storage::LocalMediaFile::capture(
            std::fs::canonicalize(path).map_err(|_| Error::FileChanged)?,
            file,
        )
        .map_err(|_| Error::FileChanged)
    })
}

pub(super) fn local_file(entry: &booru_storage::LocalMediaFile, handoff: bool) -> Result<Reply> {
    with_checked_file(&entry.path, |file, path| {
        if !entry.matches(file).map_err(|_| Error::FileChanged)? {
            return Err(Error::FileChanged);
        }
        verify_format(file, path)?;
        if handoff {
            return launch(path.as_os_str(), windows_sys::w!("open"));
        }
        Ok(Reply::Done)
    })
}

pub(super) fn delete_local(entry: &booru_storage::LocalMediaFile) -> Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_DISPOSITION_INFO, FileDispositionInfo, SetFileInformationByHandle,
    };
    with_pinned_file(&entry.path, true, |file, path| {
        if !entry.matches(file).map_err(|_| Error::FileChanged)? {
            return Err(Error::FileChanged);
        }
        verify_format(file, path)?;
        let info = FILE_DISPOSITION_INFO { DeleteFile: true };
        // SAFETY: the handle and the disposition buffer live through this call.
        let ok = unsafe {
            SetFileInformationByHandle(
                file.as_raw_handle(),
                FileDispositionInfo,
                std::ptr::from_ref(&info).cast(),
                size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        };
        if ok == 0 {
            return Err(Error::FileFailed);
        }
        Ok(())
    })
}

fn with_checked_file<T>(
    file_path: &Path,
    use_file: impl FnOnce(&mut File, &Path) -> Result<T>,
) -> Result<T> {
    with_pinned_file(file_path, false, use_file)
}

fn with_pinned_file<T>(
    file_path: &Path,
    delete: bool,
    use_file: impl FnOnce(&mut File, &Path) -> Result<T>,
) -> Result<T> {
    let path = shell_path(file_path)?;
    // Pin each directory from the root down. A file handle alone does not pin the
    // names of its ancestors. Open each component itself, including reparse points.
    let mut directories = Vec::new();
    for parent in path
        .ancestors()
        .skip(1)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        let directory = locked(parent, FILE_FLAG_BACKUP_SEMANTICS, false)?;
        if !directory
            .metadata()
            .map_err(|_| Error::FileChanged)?
            .is_dir()
        {
            return Err(Error::FileChanged);
        }
        directories.push(directory);
    }
    let mut file = locked(&path, 0, delete)?;
    // Keep every handle until the synchronous file action has returned.
    let result = use_file(&mut file, &path);
    drop(file);
    drop(directories);
    result
}

fn locked(path: &Path, flags: u32, delete: bool) -> Result<File> {
    let mut options = OpenOptions::new();
    if delete {
        use windows_sys::Win32::{Foundation::GENERIC_READ, Storage::FileSystem::DELETE};
        options.access_mode(GENERIC_READ | DELETE);
    }
    let file = options
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | flags)
        .open(path)
        .map_err(|_| Error::FileChanged)?;
    if file
        .metadata()
        .map_err(|_| Error::FileChanged)?
        .file_attributes()
        & FILE_ATTRIBUTE_REPARSE_POINT
        != 0
    {
        return Err(Error::FileChanged);
    }
    Ok(file)
}

fn shell_path(saved: &Path) -> Result<PathBuf> {
    let mut components = saved.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return Err(Error::FileChanged);
    };
    let (Prefix::Disk(drive) | Prefix::VerbatimDisk(drive)) = prefix.kind() else {
        return Err(Error::FileChanged);
    };
    if components.next() != Some(Component::RootDir) || saved.file_name().is_none() {
        return Err(Error::FileChanged);
    }
    // The Windows shell expects a DOS path. Convert canonical disk paths only
    // when DOS normalization cannot reinterpret any component.
    append_shell_components(disk_root(drive), components).ok_or(Error::FileChanged)
}

fn disk_root(drive: u8) -> PathBuf {
    PathBuf::from(format!("{}:\\", char::from(drive)))
}

fn append_shell_components(mut path: PathBuf, components: Components<'_>) -> Option<PathBuf> {
    for component in components {
        let Component::Normal(name) = component else {
            return None;
        };
        let bytes = name.as_encoded_bytes();
        if bytes.ends_with(b".")
            || bytes.ends_with(b" ")
            || bytes.iter().any(|b| matches!(b, b':' | b'/' | b'\\' | 0))
        {
            return None;
        }
        path.push(name);
    }
    Some(path)
}

fn launch(target: &OsStr, verb: PCWSTR) -> Result<Reply> {
    let target: Vec<u16> = target.encode_wide().chain([0]).collect();
    let mut request = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: verb,
        lpFile: target.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    // This runs on the bridge's blocking worker. Balance even S_FALSE with
    // CoUninitialize and keep the path buffer alive throughout the shell call.
    unsafe {
        if CoInitializeEx(
            std::ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        ) < 0
        {
            return Err(Error::OpenFailed);
        }
        let launched = ShellExecuteExW(&mut request) != 0;
        CoUninitialize();
        if launched {
            Ok(Reply::Done)
        } else {
            Err(Error::OpenFailed)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use booru_core::{PostId, SiteId};
    use booru_storage::FileStore;
    use std::{fs, process::Command};

    const PNG: &[u8] = include_bytes!("../../../icons/icon.png");

    fn save(dir: &Path, extension: &str, data: &[u8]) -> SavedFile {
        let id = PostId {
            site: SiteId::new("danbooru").unwrap(),
            number: 1,
        };
        FileStore::in_directory(dir)
            .save(&id, Some(extension), data)
            .unwrap()
    }

    fn rejected(saved: &SavedFile) -> Error {
        open_with(saved, |_| panic!("a rejected path reached the shell"))
            .expect_err("an unsafe path was accepted")
    }

    #[test]
    fn folder_paths_preserve_unicode_and_normalize_canonical_locations_for_the_shell() {
        for (input, expected) in [
            (r"C:\", r"C:\"),
            (r"\\?\C:\Профили\Мои загрузки", r"C:\Профили\Мои загрузки"),
            (r"\\?\UNC\server\share\cache", r"\\server\share\cache"),
            (r"\\server\share", r"\\server\share\"),
        ] {
            assert_eq!(
                folder_shell_path(Path::new(input)).unwrap(),
                Path::new(expected)
            );
        }
        for input in [r"C:cache", r"\\.\C:\cache", r"\\?\C:\cache."] {
            assert!(matches!(
                folder_shell_path(Path::new(input)),
                Err(Error::InvalidFolder)
            ));
        }
    }

    #[test]
    fn verified_unicode_path_stays_pinned_until_the_shell_returns() {
        let root = tempfile::tempdir().unwrap();
        let dir = fs::canonicalize(root.path()).unwrap().join("Мои загрузки");
        let saved = save(&dir, "png", PNG);
        let replacement = save(root.path(), "png", PNG);
        let new_dir = root.path().join("moved");
        let error = open_with(&saved, |path| {
            assert_eq!(path, shell_path(&saved.path).unwrap());
            assert_eq!(fs::read(path).unwrap(), PNG);
            assert!(fs::rename(&dir, &new_dir).is_err());
            assert!(fs::rename(&replacement.path, path).is_err());
            assert!(fs::OpenOptions::new().write(true).open(path).is_err());
            assert!(fs::remove_file(path).is_err());
            Err(Error::OpenFailed)
        });
        assert!(matches!(error, Err(Error::OpenFailed)));
        assert!(matches!(
            open_with(&saved, |_| Ok(Reply::Done)),
            Ok(Reply::Done)
        ));
        fs::rename(&dir, &new_dir).unwrap();
    }

    #[test]
    fn missing_replaced_and_edited_files_are_rejected() {
        let root = tempfile::tempdir().unwrap();
        let saved = save(root.path(), "png", PNG);
        let edited = save(root.path(), "png", PNG);
        let original = saved.path.with_extension("old");
        fs::rename(&saved.path, &original).unwrap();
        assert!(matches!(rejected(&saved), Error::FileChanged));
        fs::copy(&original, &saved.path).unwrap();
        assert!(matches!(rejected(&saved), Error::FileChanged));

        let mut bytes = PNG.to_vec();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(&edited.path, &bytes).unwrap();
        assert!(matches!(rejected(&edited), Error::FileChanged));
    }

    #[test]
    fn unsupported_extension_or_signature_is_rejected() {
        let root = tempfile::tempdir().unwrap();
        let wrong_extension = save(root.path(), "jpg", PNG);
        let unknown_signature = save(root.path(), "png", b"unrecognized media");
        assert!(matches!(
            rejected(&wrong_extension),
            Error::UnsupportedImage
        ));
        assert!(matches!(
            rejected(&unknown_signature),
            Error::UnsupportedImage
        ));
    }

    #[test]
    fn an_ancestor_junction_cannot_redirect_to_the_original_file() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("downloads");
        let saved = save(&dir, "png", PNG);
        let moved = root.path().join("moved");
        fs::rename(&dir, &moved).unwrap();
        let output = Command::new("powershell.exe")
            .args([
                "-NoProfile", "-NonInteractive", "-Command",
                "New-Item -ItemType Junction -Path $env:BOORUR_TEST_JUNCTION -Target $env:BOORUR_TEST_TARGET -ErrorAction Stop",
            ])
            .env("BOORUR_TEST_JUNCTION", &dir)
            .env("BOORUR_TEST_TARGET", &moved)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(fs::read(&saved.path).unwrap(), PNG);
        assert!(matches!(rejected(&saved), Error::FileChanged));
        fs::remove_dir(&dir).unwrap();
    }
}
