use std::{fs, path::Path};

use booru_core::{Post, PostId, Rating, RatingSelection, SiteId, Tag};
use booru_storage::{
    AppPaths, BookmarkView, CachePolicy, CacheStore, DataClass, History, HistoryPolicy,
    Maintenance, MaintenanceError, MetadataStore, open_profile, restore_profile,
};

fn profile(root: &Path) -> AppPaths {
    AppPaths::new(root.join("config"), root.join("data"), root.join("cache"))
}

fn post() -> Post {
    Post::new(
        PostId {
            site: SiteId::new("example").unwrap(),
            number: u64::MAX,
        },
        ["one", "two", "one"]
            .map(|tag| Tag::new(tag).unwrap())
            .to_vec(),
        Rating::Safe,
        Some("https://example.invalid/preview?private".into()),
        None,
    )
}

const PREVIEW: &[u8] = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff!\xf9\x04\x00\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";

#[test]
fn inventory_and_cache_cleanup_distinguish_payload_from_database_size() {
    let root = tempfile::tempdir().unwrap();
    let paths = profile(root.path());
    let post = post();
    let mut store = MetadataStore::open(&paths).unwrap();
    store.save_bookmark(&post, &[], Some(PREVIEW)).unwrap();
    let mut cache = CacheStore::open(&paths, CachePolicy::default()).unwrap();
    cache.put_thumbnail(&post.id, "preview", b"four").unwrap();
    let persisted = Maintenance::open(&paths).unwrap();
    let row = persisted
        .inventory()
        .unwrap()
        .into_iter()
        .find(|row| row.class == DataClass::Thumbnails)
        .unwrap();
    assert_eq!(row.payload_bytes, Some(4));
    assert!(row.file_bytes.is_none());
    let row = persisted
        .inventory()
        .unwrap()
        .into_iter()
        .find(|row| row.class == DataClass::CacheDatabase)
        .unwrap();
    assert!(row.file_bytes.unwrap() > 4);
    assert_eq!(cache.clear_thumbnails().unwrap(), 1);
    assert_eq!(
        store
            .bookmark_thumbnail(&post.id, |_| RatingSelection::Default)
            .unwrap()
            .unwrap()
            .bytes,
        PREVIEW
    );
}

#[test]
fn relocation_refuses_open_profile_then_switches_with_original_intact() {
    let root = tempfile::tempdir().unwrap();
    let paths = profile(root.path());
    let current = open_profile(&paths).unwrap();
    let mut store = MetadataStore::open(&current).unwrap();
    store.save_post(&post()).unwrap();
    drop(current);
    assert!(matches!(
        Maintenance::open(&paths),
        Err(MaintenanceError::Busy)
    ));
    drop(store);
    let mut maintenance = Maintenance::open(&paths).unwrap();
    assert!(matches!(open_profile(&paths), Err(MaintenanceError::Busy)));
    let target = root.path().join("moved-data");
    maintenance.relocate(DataClass::Metadata, &target).unwrap();
    drop(maintenance);
    let current = open_profile(&paths).unwrap();
    assert_eq!(current.config_dir(), paths.config_dir());
    assert_eq!(current.data_dir(), target.canonicalize().unwrap());
    assert_eq!(current.downloads_dir(), paths.downloads_dir());
    assert!(paths.metadata_file().is_file());
    assert!(
        MetadataStore::open(&current)
            .unwrap()
            .get_post(&post().id)
            .unwrap()
            .is_some()
    );
}

#[test]
fn backup_restores_the_library_in_a_new_profile() {
    let root = tempfile::tempdir().unwrap();
    let paths = profile(root.path());
    let post = post();
    let mut db = MetadataStore::open(&paths).unwrap();
    db.save_post(&post).unwrap();
    let parent = db.create_bookmark_folder(None, "Parent").unwrap();
    let child = db.create_bookmark_folder(Some(parent), "Child").unwrap();
    db.save_bookmark(&post, &[parent, child], Some(PREVIEW))
        .unwrap();
    db.set_bookmark_cover(child, Some(&post.id)).unwrap();
    drop(db);
    let history = History::open(&paths, HistoryPolicy::Forever, 0).unwrap();
    history
        .favorite(&post.id.site, &Tag::new("favorite").unwrap(), true)
        .unwrap();
    drop(history);
    rusqlite::Connection::open(paths.history_file())
        .unwrap()
        .execute(
            "INSERT INTO recent VALUES ('example', 'private-search-sentinel', 0)",
            [],
        )
        .unwrap();
    fs::create_dir_all(paths.downloads_dir().join("example/.partial-old")).unwrap();
    fs::write(
        paths.downloads_dir().join("example/complete.bin"),
        b"content",
    )
    .unwrap();
    fs::write(
        paths.downloads_dir().join("example/.partial-old/file"),
        b"incomplete",
    )
    .unwrap();
    fs::write(paths.session_file(), b"private-session").unwrap();
    let backup = root.path().join("backup");
    Maintenance::open(&paths).unwrap().backup(&backup).unwrap();
    let restored = restore_profile(&backup, &root.path().join("restored")).unwrap();
    let mut db = MetadataStore::open(&restored).unwrap();
    let saved = db.get_post(&post.id).unwrap().unwrap();
    assert_eq!(saved.tags, post.tags);
    assert!(saved.preview_url().is_none());
    assert_eq!(
        db.bookmark_list(BookmarkView::Folder(parent), |_| RatingSelection::Default)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        db.bookmark_list(BookmarkView::Folder(child), |_| RatingSelection::Default)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        db.bookmark_cover(child, |_| RatingSelection::Default)
            .unwrap()
            .unwrap()
            .bytes,
        PREVIEW
    );
    let mut history = History::open(&restored, HistoryPolicy::Forever, 0).unwrap();
    assert_eq!(
        history.favorites(&post.id.site).unwrap(),
        [Tag::new("favorite").unwrap()]
    );
    assert!(history.recent(0).unwrap().is_empty());
    assert!(!restored.session_file().exists());
    assert!(!restored.cache_file().exists());
    assert_eq!(
        fs::read(restored.downloads_dir().join("example/complete.bin")).unwrap(),
        b"content"
    );
    assert!(
        !restored
            .downloads_dir()
            .join("example/.partial-old")
            .exists()
    );
    assert!(restore_profile(&backup, restored.config_dir().parent().unwrap()).is_err());
}

#[test]
fn failed_activation_keeps_old_location_and_a_readable_copy() {
    let root = tempfile::tempdir().unwrap();
    let paths = profile(root.path());
    MetadataStore::open(&paths)
        .unwrap()
        .save_post(&post())
        .unwrap();
    let mut maintenance = Maintenance::open(&paths).unwrap();
    let blocker = paths.config_dir().join("locations.json");
    fs::create_dir(&blocker).unwrap();
    let target = root.path().join("moved-data");
    assert!(maintenance.relocate(DataClass::Metadata, &target).is_err());
    fs::remove_dir(&blocker).unwrap();
    drop(maintenance);
    let active = open_profile(&paths).unwrap();
    assert_eq!(active.data_dir(), paths.data_dir());
    let copy = AppPaths::new(paths.config_dir(), target, paths.cache_dir());
    for candidate in [active, copy] {
        assert!(
            MetadataStore::open(&candidate)
                .unwrap()
                .get_post(&post().id)
                .unwrap()
                .is_some()
        );
    }
}

#[test]
fn incomplete_backup_and_overlapping_destinations_leave_profile_readable() {
    let root = tempfile::tempdir().unwrap();
    let paths = profile(root.path());
    MetadataStore::open(&paths)
        .unwrap()
        .save_post(&post())
        .unwrap();
    let mut maintenance = Maintenance::open(&paths).unwrap();
    assert!(matches!(
        maintenance.backup(&paths.data_dir().join("nested")),
        Err(MaintenanceError::Overlap(_))
    ));
    assert!(matches!(
        maintenance.relocate(DataClass::Downloads, root.path()),
        Err(MaintenanceError::Overlap(_))
    ));
    let backup = root.path().join("backup");
    maintenance.backup(&backup).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(backup.join("data/metadata.sqlite3"))
        .unwrap()
        .set_len(10)
        .unwrap();
    let restored = root.path().join("restored");
    assert!(matches!(
        restore_profile(&backup, &restored),
        Err(MaintenanceError::InvalidBackup)
    ));
    assert!(!restored.exists());
    assert!(
        MetadataStore::open(&paths)
            .unwrap()
            .get_post(&post().id)
            .unwrap()
            .is_some()
    );
}

#[test]
fn snapshot_includes_committed_wal_data_and_retains_source() {
    let root = tempfile::tempdir().unwrap();
    let paths = profile(root.path());
    drop(MetadataStore::open(&paths).unwrap());
    let sql = rusqlite::Connection::open(paths.metadata_file()).unwrap();
    sql.execute_batch("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0; BEGIN; SELECT count(*) FROM posts;")
        .unwrap();
    MetadataStore::open(&paths)
        .unwrap()
        .save_post(&post())
        .unwrap();
    assert!(
        paths
            .data_dir()
            .join("metadata.sqlite3-wal")
            .metadata()
            .unwrap()
            .len()
            > 0
    );
    let output = root.path().join("backup");
    Maintenance::open(&paths).unwrap().backup(&output).unwrap();
    assert!(!output.join("data/metadata.sqlite3-wal").exists());
    drop(sql);
    let restored = restore_profile(&output, &root.path().join("restored")).unwrap();
    assert_eq!(
        MetadataStore::open(&restored)
            .unwrap()
            .get_post(&post().id)
            .unwrap()
            .unwrap()
            .tags,
        post().tags
    );
}

#[cfg(unix)]
#[test]
fn linked_files_abort_transfer_without_publishing_a_partial_copy() {
    use std::os::unix::fs::symlink;

    let root = tempfile::tempdir().unwrap();
    let paths = profile(root.path());
    MetadataStore::open(&paths)
        .unwrap()
        .save_post(&post())
        .unwrap();
    fs::create_dir(paths.downloads_dir()).unwrap();
    let outside = root.path().join("outside");
    fs::write(&outside, b"sentinel").unwrap();
    symlink(&outside, paths.downloads_dir().join("linked")).unwrap();
    let mut maintenance = Maintenance::open(&paths).unwrap();
    let backup = root.path().join("backup");
    let downloads = root.path().join("moved-downloads");
    assert!(matches!(
        maintenance.backup(&backup),
        Err(MaintenanceError::InvalidEntry(_))
    ));
    assert!(matches!(
        maintenance.relocate(DataClass::Downloads, &downloads),
        Err(MaintenanceError::InvalidEntry(_))
    ));
    assert!(!backup.exists());
    assert!(!downloads.exists());
    assert_eq!(fs::read(outside).unwrap(), b"sentinel");
    assert!(
        MetadataStore::open(&paths)
            .unwrap()
            .get_post(&post().id)
            .unwrap()
            .is_some()
    );
}

#[test]
fn bad_location_document_prevents_opening_fallback() {
    let root = tempfile::tempdir().unwrap();
    let defaults = profile(root.path());
    fs::create_dir(defaults.config_dir()).unwrap();
    fs::write(
        defaults.config_dir().join("locations.json"),
        br#"{"version":2,"data":"/data","cache":"/cache","downloads":"/downloads"}"#,
    )
    .unwrap();
    assert!(matches!(
        open_profile(&defaults),
        Err(MaintenanceError::InvalidLocations)
    ));
    assert!(!defaults.data_dir().exists());
}

#[test]
fn cache_ttl_limit_and_namespace_cleanup_are_independent() {
    use booru_storage::CacheKey;
    use std::time::Duration;

    let root = tempfile::tempdir().unwrap();
    let paths = profile(root.path());
    let mut store = CacheStore::open(&paths, CachePolicy::default()).unwrap();
    let post = post();
    let named = |namespace| CacheKey::Named {
        namespace,
        key: "key",
    };
    store.put_thumbnail(&post.id, "preview", b"one").unwrap();
    store
        .put(named("first"), b"two", Duration::from_secs(60))
        .unwrap();
    store
        .put(named("second"), b"three", Duration::from_secs(60))
        .unwrap();
    assert_eq!(store.clear_named("first").unwrap(), 1);
    assert_eq!(store.expire().unwrap(), 0);
    assert_eq!(store.set_limit(5).unwrap(), 1);
    store.set_thumbnail_ttl(Duration::ZERO);
    store.put_thumbnail(&post.id, "preview", b"four").unwrap();
    assert_eq!(store.clear_thumbnails().unwrap(), 0);
    assert_eq!(store.get(named("second")).unwrap().unwrap(), b"three");
}

#[cfg(target_os = "linux")]
#[test]
fn write_failures_leave_the_previous_profile_and_backup_readable() {
    const CHILD_ROOT: &str = "BOORUR_MAINTENANCE_WRITE_FAILURE_TEST_ROOT";
    if let Some(root) = std::env::var_os(CHILD_ROOT) {
        let root = Path::new(&root);
        let source_root = root.join("source");
        let paths = profile(&source_root);
        let mut maintenance = Maintenance::open(&paths).unwrap();
        let to_backup = root.join("failed-backup");
        let to_restore = root.join("failed-restore");
        let to_move = root.join("failed-move");
        assert!(maintenance.backup(&to_backup).is_err());
        assert!(
            maintenance
                .relocate(DataClass::Downloads, &to_move)
                .is_err()
        );
        assert!(restore_profile(&root.join("good-backup"), &to_restore).is_err());
        assert!(!to_backup.exists());
        assert!(!to_move.exists());
        assert!(!to_restore.exists());
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let paths = profile(&root.path().join("source"));
    fs::create_dir_all(paths.downloads_dir()).unwrap();
    let original = vec![b'x'; 32 * 1024];
    fs::write(paths.downloads_dir().join("large.bin"), &original).unwrap();
    let mut metadata = MetadataStore::open(&paths).unwrap();
    metadata.save_post(&post()).unwrap();
    drop(metadata);
    let backup = root.path().join("good-backup");
    Maintenance::open(&paths).unwrap().backup(&backup).unwrap();

    let child = std::process::Command::new("bash")
        .args([
            "-c",
            r#"trap '' XFSZ && ulimit -f 2 && exec "$@" "#,
            "write-failure",
        ])
        .arg(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "write_failures_leave_the_previous_profile_and_backup_readable",
        ])
        .env(CHILD_ROOT, root.path())
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "{}
{}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr)
    );
    let active = open_profile(&paths).unwrap();
    assert_eq!(active.downloads_dir(), paths.downloads_dir());
    assert_eq!(
        fs::read(active.downloads_dir().join("large.bin")).unwrap(),
        original
    );
    let restored = restore_profile(&backup, &root.path().join("restored")).unwrap();
    assert_eq!(
        fs::read(restored.downloads_dir().join("large.bin")).unwrap(),
        original
    );
    assert!(
        MetadataStore::open(&restored)
            .unwrap()
            .get_post(&post().id)
            .unwrap()
            .is_some()
    );
}

#[test]
fn same_length_corruption_in_backup_media_is_rejected() {
    let root = tempfile::tempdir().unwrap();
    let paths = profile(root.path());
    fs::create_dir_all(paths.downloads_dir()).unwrap();
    fs::write(paths.downloads_dir().join("media.bin"), b"good").unwrap();
    let backup = root.path().join("backup");
    Maintenance::open(&paths).unwrap().backup(&backup).unwrap();
    fs::write(backup.join("data/downloads/media.bin"), b"oops").unwrap();
    let target = root.path().join("target");
    assert!(matches!(
        restore_profile(&backup, &target),
        Err(MaintenanceError::InvalidBackup)
    ));
    assert!(!target.exists());
    assert_eq!(
        fs::read(paths.downloads_dir().join("media.bin")).unwrap(),
        b"good"
    );
}

#[test]
fn relocation_refuses_unreadable_metadata_schema_before_switching_paths() {
    let root = tempfile::tempdir().unwrap();
    let paths = profile(root.path());
    drop(MetadataStore::open(&paths).unwrap());
    rusqlite::Connection::open(paths.metadata_file())
        .unwrap()
        .pragma_update(None, "user_version", 999)
        .unwrap();
    let target = root.path().join("target");
    let mut maintenance = Maintenance::open(&paths).unwrap();
    assert!(maintenance.relocate(DataClass::Metadata, &target).is_err());
    assert!(!target.exists());
}

#[test]
fn explicit_cache_compaction_recovers_space_without_removing_named_entries() {
    use booru_storage::CacheKey;
    use std::time::Duration;

    let root = tempfile::tempdir().unwrap();
    let paths = profile(root.path());
    let mut cache = CacheStore::open(&paths, CachePolicy::default()).unwrap();
    let named = CacheKey::Named {
        namespace: "kept",
        key: "key",
    };
    cache.put(named, b"keep", Duration::from_secs(60)).unwrap();
    cache
        .put_thumbnail(&post().id, "preview", &vec![0; 128 * 1024])
        .unwrap();
    let before = fs::metadata(paths.cache_file()).unwrap().len();
    cache.clear_thumbnails().unwrap();
    cache.compact().unwrap();
    assert!(fs::metadata(paths.cache_file()).unwrap().len() < before);
    assert_eq!(cache.get(named).unwrap().unwrap(), b"keep");
}

#[test]
#[cfg(any(target_os = "linux", windows))]
fn portable_local_media_accepts_only_verified_files_inside_downloads() {
    let root = tempfile::tempdir().unwrap();
    let paths = profile(root.path());
    let post = post();
    let downloads = booru_storage::FileStore::new(&paths);
    let internal = downloads
        .save(&post.id, Some("png"), b"good".as_slice())
        .unwrap();
    let replaced = downloads
        .save(&post.id, Some("png"), b"old!".as_slice())
        .unwrap();
    let external = booru_storage::FileStore::in_directory(root.path().join("external-sentinel"))
        .save(&post.id, Some("png"), b"outside".as_slice())
        .unwrap();
    let mut db = MetadataStore::open(&paths).unwrap();
    for file in [&internal, &replaced, &external] {
        db.record_local_media(&post, file).unwrap();
    }
    drop(db);
    fs::remove_file(&replaced.path).unwrap();
    fs::write(&replaced.path, b"new!").unwrap();

    let backup = root.path().join("backup");
    let mut admin = Maintenance::open(&paths).unwrap();
    let moved = root.path().join("moved");
    admin.relocate(DataClass::Downloads, &moved).unwrap();
    fs::remove_dir_all(paths.downloads_dir()).unwrap();
    admin.backup(&backup).unwrap();
    drop(admin);
    let backup_db = fs::read(backup.join("data/metadata.sqlite3")).unwrap();
    assert!(
        !backup_db
            .windows(b"external-sentinel".len())
            .any(|bytes| bytes == b"external-sentinel")
    );

    let restored = restore_profile(&backup, &root.path().join("restored")).unwrap();
    let rows = MetadataStore::open(&restored)
        .unwrap()
        .local_media_page("", None, 10, |_| RatingSelection::Default)
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].file.path,
        restored
            .downloads_dir()
            .join(internal.path.file_name().unwrap())
    );
    assert!(rows[0].file.open_matching().is_ok());
}
