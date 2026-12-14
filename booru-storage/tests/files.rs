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
