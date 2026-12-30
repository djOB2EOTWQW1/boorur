use booru_core::{PostId, SiteId};
use booru_storage::{AppPaths, FileStore, FileStoreError};
use std::fs;
use std::io::{self, Read};
use std::sync::Barrier;
use std::thread;
use tempfile::tempdir;

fn post(site: &str) -> PostId {
    PostId {
        site: SiteId::new(site).unwrap(),
        number: 42,
    }
}

// Chain this after a byte slice to observe the store between two source reads.
struct ReadStep<F>(F);

impl<F: FnMut(&mut [u8]) -> io::Result<usize>> Read for ReadStep<F> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        (self.0)(buf)
    }
}

#[test]
fn default_store_creates_downloads_on_save_and_names_files_by_post() {
    let root = tempdir().unwrap();
    let paths = AppPaths::new(
        root.path().join("cfg"),
        root.path().join("data"),
        root.path().join("cache"),
    );
    let store = FileStore::new(&paths);
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);

    for (site, extension, name, bytes) in [
        (
            "danbooru",
            Some("JPG"),
            "post-danbooru-42.jpg",
            b"first".as_slice(),
        ),
        ("yande.re", Some("jpg"), "post-yande.re-42.jpg", b"second"),
        ("danbooru", None, "post-danbooru-42.bin", b""),
        (
            "other",
            Some("A123456789"),
            "post-other-42.a123456789",
            b"x",
        ),
    ] {
        let saved = store.save(&post(site), extension, bytes).unwrap();
        assert_eq!(saved.path, paths.downloads_dir().join(name));
        assert_eq!(saved.bytes_written, bytes.len() as u64);
        assert_eq!(fs::read(saved.path).unwrap(), bytes);
    }
}

#[test]
fn invalid_extension_fails_before_creating_the_directory() {
    let root = tempdir().unwrap();
    let directory = root.path().join("custom");
    let store = FileStore::in_directory(&directory);
    for invalid in ["", ".jpg", "../jpg", "a\\b", "ф", "12345678901"] {
        assert!(matches!(
            store.save(&post("example"), Some(invalid), io::empty()),
            Err(FileStoreError::InvalidExtension)
        ));
    }
    assert!(!directory.exists());
}

#[test]
fn final_name_becomes_visible_only_after_the_complete_stream() {
    let root = tempdir().unwrap();
    let directory = root.path().join("custom");
    let store = FileStore::in_directory(&directory);
    let path = directory.join("post-example-42.bin");
    let step = ReadStep(|_: &mut [u8]| {
        assert!(!path.try_exists()?);
        Ok(0)
    });
    let source = b"first".as_slice().chain(step).chain(b"second".as_slice());
    let saved = store.save(&post("example"), None, source).unwrap();
    assert_eq!(saved.path, path);
    assert_eq!(saved.bytes_written, 11);
    assert_eq!(fs::read(path).unwrap(), b"firstsecond");
    assert_eq!(fs::read_dir(directory).unwrap().count(), 1);
}

#[test]
fn collisions_preserve_existing_files_and_return_the_first_free_name() {
    let root = tempdir().unwrap();
    let store = FileStore::in_directory(root.path());
    let base = root.path().join("post-example-42.png");
    let first = root.path().join("post-example-42 (1).png");
    fs::write(&base, b"old base").unwrap();
    fs::write(&first, b"old copy").unwrap();

    let saved = store
        .save(&post("example"), Some("png"), b"new".as_slice())
        .unwrap();
    assert_eq!(saved.path, root.path().join("post-example-42 (2).png"));
    assert_eq!(saved.bytes_written, 3);
    assert_eq!(fs::read(saved.path).unwrap(), b"new");
    assert_eq!(fs::read(base).unwrap(), b"old base");
    assert_eq!(fs::read(first).unwrap(), b"old copy");
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 3);
}

#[test]
fn concurrent_writers_publish_their_own_complete_streams() {
    let root = tempdir().unwrap();
    let store = FileStore::in_directory(root.path());
    let ready = Barrier::new(2);
    let write = |bytes: &[u8]| {
        let step = ReadStep(|_: &mut [u8]| {
            ready.wait();
            #[cfg(unix)]
            {
                let directories = fs::read_dir(root.path()).map(|entries| {
                    entries
                        .filter(|entry| entry.as_ref().is_ok_and(|e| e.path().is_dir()))
                        .count()
                });
                // Both writers must finish observing the staging area before either publishes.
                ready.wait();
                assert_eq!(directories?, 2);
            }
            Ok(0)
        });
        store
            .save(&post("example"), None, bytes.chain(step))
            .unwrap()
    };
    let (a, b) = thread::scope(|scope| {
        let a = scope.spawn(|| write(b"alpha"));
        let b = write(b"beta");
        (a.join().unwrap(), b)
    });
    assert_ne!(a.path, b.path);
    assert_eq!(fs::read(a.path).unwrap(), b"alpha");
    assert_eq!(fs::read(b.path).unwrap(), b"beta");
    assert_eq!((a.bytes_written, b.bytes_written), (5, 4));
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
}

#[test]
fn interrupted_input_leaves_existing_file_intact_and_allows_retry() {
    let root = tempdir().unwrap();
    let store = FileStore::in_directory(root.path());
    let id = post("example");
    let base = root.path().join("post-example-42.bin");
    fs::write(&base, b"keep").unwrap();
    let step = ReadStep(|_: &mut [u8]| Err(io::Error::from(io::ErrorKind::UnexpectedEof)));
    let error = store
        .save(&id, None, b"partial".as_slice().chain(step))
        .unwrap_err();
    assert!(matches!(error, FileStoreError::Io {path, source}
        if path == base && source.kind() == io::ErrorKind::UnexpectedEof));
    assert_eq!(fs::read(base).unwrap(), b"keep");
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);

    let saved = store.save(&id, None, b"complete".as_slice()).unwrap();
    assert_eq!(saved.path, root.path().join("post-example-42 (1).bin"));
    assert_eq!(fs::read(saved.path).unwrap(), b"complete");
}

#[test]
fn failed_publication_removes_staging_file_and_allows_retry() {
    let root = tempdir().unwrap();
    let store = FileStore::in_directory(root.path());
    // The domain accepts long site identifiers. The filesystem rejects this filename.
    let id = post(&"x".repeat(4096));
    let attempted_path = root.path().join(format!("post-{}-42.bin", id.site));
    let error = store.save(&id, None, b"complete".as_slice()).unwrap_err();
    assert!(matches!(error, FileStoreError::Io {path, ..} if path == attempted_path));
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);

    let saved = store
        .save(&post("example"), None, b"retry".as_slice())
        .unwrap();
    assert_eq!(fs::read(saved.path).unwrap(), b"retry");
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::env;
    use std::io::Write;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    use std::path::{Path, PathBuf};
    use std::process::{self, Command};

    #[test]
    fn download_permissions() {
        const CHILD: &str = "BOORU_TEST_DOWNLOAD_UMASK";
        if env::var_os(CHILD).is_some() {
            let store = FileStore::in_directory(".");
            fs::File::create_new("reference").unwrap();
            store
                .save(&post("example"), None, b"new".as_slice())
                .unwrap();
            return;
        }

        // Only the child changes its umask. Pass paths as arguments, including spaces.
        for mask in ["0022", "0002", "0077", "0000"] {
            let root = tempdir().unwrap();
            let base = root.path().join("post-example-42.bin");
            fs::File::options()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(&base)
                .unwrap()
                .write_all(b"old")
                .unwrap();
            let original = fs::metadata(&base).unwrap();
            let output = Command::new("sh")
                .args([
                    "-c",
                    r#"umask "$1" && exec "$2" --exact unix::download_permissions"#,
                    "sh",
                    mask,
                ])
                .arg(env::current_exe().unwrap())
                .current_dir(root.path())
                .env(CHILD, mask)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "umask {mask}: {}",
                String::from_utf8_lossy(&output.stdout)
            );
            let reference = fs::metadata(root.path().join("reference")).unwrap();
            let saved = root.path().join("post-example-42 (1).bin");
            let actual = fs::metadata(&saved).unwrap().mode() & 0o777;
            let expected = reference.mode() & 0o777;
            assert_eq!(
                actual, expected,
                "umask {mask}: {actual:04o} vs {expected:04o}"
            );
            assert_eq!(fs::read(saved).unwrap(), b"new");
            assert_eq!(fs::read(&base).unwrap(), b"old");
            assert_eq!(fs::metadata(&base).unwrap().mode(), original.mode());
        }
    }

    fn only_entry(directory: &Path) -> PathBuf {
        let mut entries = fs::read_dir(directory).unwrap();
        let entry = entries.next().unwrap().unwrap();
        assert!(entries.next().is_none());
        entry.path()
    }

    fn staged_file(directory: &Path) -> PathBuf {
        let partial = only_entry(directory);
        assert!(
            partial
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(".partial-")
        );
        let metadata = fs::symlink_metadata(&partial).unwrap();
        assert!(metadata.is_dir());
        assert_eq!(metadata.mode() & 0o077, 0);
        only_entry(&partial)
    }

    #[test]
    fn publication_preserves_the_private_staged_file_inode() {
        let root = tempdir().unwrap();
        let store = FileStore::in_directory(root.path());
        let mut staged = None;
        let step = ReadStep(|_: &mut [u8]| {
            let path = staged_file(root.path());
            assert_eq!(fs::read(&path)?, b"first");
            staged = Some(fs::metadata(path)?);
            Ok(0)
        });
        let source = b"first".as_slice().chain(step).chain(b"second".as_slice());
        let saved = store.save(&post("example"), None, source).unwrap();
        let before = staged.unwrap();
        let after = fs::metadata(&saved.path).unwrap();
        assert_eq!(before.dev(), fs::metadata(root.path()).unwrap().dev());
        assert_eq!((before.dev(), before.ino()), (after.dev(), after.ino()));
        assert_eq!(only_entry(root.path()), saved.path);
        assert_eq!(fs::read(saved.path).unwrap(), b"firstsecond");
    }

    #[test]
    fn abrupt_exit_leaves_partial_data_only_in_a_private_directory() {
        const CHILD: &str = "BOORU_TEST_EXIT_DURING_DOWNLOAD";
        if env::var_os(CHILD).is_some() {
            let step = ReadStep(|_: &mut [u8]| -> io::Result<usize> { process::exit(42) });
            let source = b"partial".as_slice().chain(step);
            FileStore::in_directory(".")
                .save(&post("example"), None, source)
                .unwrap();
            panic!("expected exit during the download");
        }

        let root = tempdir().unwrap();
        let status = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "unix::abrupt_exit_leaves_partial_data_only_in_a_private_directory",
            ])
            .current_dir(root.path())
            .env(CHILD, "1")
            .output()
            .unwrap()
            .status;
        assert_eq!(status.code(), Some(42));
        assert_eq!(fs::read(staged_file(root.path())).unwrap(), b"partial");
    }
}

#[test]
fn publication_captures_metadata_from_the_file_handle() {
    let dir = tempdir().unwrap();
    let saved = FileStore::in_directory(dir.path())
        .save(&post("danbooru"), Some("png"), b"abc".as_slice())
        .unwrap();
    let identity = saved.published_identity.as_deref().unwrap();
    #[cfg(not(windows))]
    {
        assert!(identity.is_file());
        assert_eq!(identity.len(), saved.bytes_written);
    }
    #[cfg(windows)]
    {
        let file = fs::File::open(&saved.path).unwrap();
        assert_eq!(
            *identity,
            booru_storage::windows_file_identity(&file).unwrap()
        );
        assert_eq!(file.metadata().unwrap().len(), saved.bytes_written);
    }
}
