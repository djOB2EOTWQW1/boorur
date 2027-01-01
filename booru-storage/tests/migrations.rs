use booru_storage::{AppPaths, MetadataStore, StorageError};
use rusqlite::{Connection, ErrorCode};
use std::fs;

fn paths(root: &tempfile::TempDir) -> AppPaths {
    AppPaths::new(
        root.path().join("config"),
        root.path().join("data"),
        root.path().join("cache"),
    )
}

fn version(conn: &Connection) -> i32 {
    conn.pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap()
}

#[test]
fn first_open_creates_only_the_metadata_database() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(&root);
    assert_eq!(
        paths.metadata_file(),
        paths.data_dir().join("metadata.sqlite3")
    );
    assert!(!paths.data_dir().exists());
    drop(MetadataStore::open(&paths).unwrap());
    assert!(!paths.config_dir().exists());
    assert!(!paths.cache_dir().exists());
    let conn = Connection::open(paths.metadata_file()).unwrap();
    assert_eq!(version(&conn), 7);
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_schema WHERE type='table' ORDER BY name")
        .unwrap();
    let tables = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(
        tables,
        [
            "bookmark_added",
            "bookmark_folders",
            "bookmark_media",
            "bookmark_members",
            "bookmark_posts",
            "bookmark_rules",
            "local_media",
            "post_tags",
            "posts",
            "sqlite_sequence"
        ]
    );
}

#[test]
fn rejects_future_and_unversioned_databases_with_their_data_intact() {
    for existing_version in [0, 8] {
        let root = tempfile::tempdir().unwrap();
        let paths = paths(&root);
        fs::create_dir(paths.data_dir()).unwrap();
        let conn = Connection::open(paths.metadata_file()).unwrap();
        conn.execute_batch(
            "CREATE TABLE existing(value TEXT); INSERT INTO existing VALUES ('preserved')",
        )
        .unwrap();
        conn.pragma_update(None, "user_version", existing_version)
            .unwrap();
        drop(conn);

        let error = MetadataStore::open(&paths).unwrap_err();
        match existing_version {
            0 => assert!(matches!(error, StorageError::UnversionedSchema)),
            _ => assert!(matches!(error, StorageError::UnsupportedVersion(8))),
        }
        let conn = Connection::open(paths.metadata_file()).unwrap();
        assert_eq!(version(&conn), existing_version);
        let value: String = conn
            .query_row("SELECT value FROM existing", [], |row| row.get(0))
            .unwrap();
        assert_eq!(value, "preserved");
    }
}

#[test]
fn failed_migration_commit_rolls_back_schema_and_version_and_can_retry() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(&root);
    fs::create_dir(paths.data_dir()).unwrap();
    let reader = Connection::open(paths.metadata_file()).unwrap();
    // In rollback-journal mode a reader permits the DDL but blocks the final commit.
    reader
        .execute_batch("PRAGMA journal_mode=DELETE; BEGIN; SELECT * FROM sqlite_schema;")
        .unwrap();
    let error = MetadataStore::open(&paths).unwrap_err();
    assert!(
        matches!(error, StorageError::Sqlite(e) if e.sqlite_error_code() == Some(ErrorCode::DatabaseBusy))
    );
    reader.execute_batch("COMMIT").unwrap();

    assert_eq!(version(&reader), 0);
    let count: u32 = reader
        .query_row("SELECT count(*) FROM sqlite_schema", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0);
    drop(MetadataStore::open(&paths).unwrap());
    assert_eq!(version(&reader), 7);
}

#[test]
fn existing_v1_posts_keep_site_number_order_and_unknown_fields() {
    use booru_core::{MediaMetadata, PostId, Rating, SiteId};
    let root = tempfile::tempdir().unwrap();
    let paths = paths(&root);
    fs::create_dir(paths.data_dir()).unwrap();
    let db = Connection::open(paths.metadata_file()).unwrap();
    db.execute_batch(include_str!("../migrations/001_initial.sql"))
        .unwrap();
    db.execute_batch("PRAGMA user_version=1;
        INSERT INTO posts VALUES ('a',x'FFFFFFFFFFFFFFFF','general','small','full');
        INSERT INTO posts VALUES ('b',x'FFFFFFFFFFFFFFFF','safe',NULL,NULL);
        INSERT INTO post_tags VALUES ('a',x'FFFFFFFFFFFFFFFF',2,'z'),('a',x'FFFFFFFFFFFFFFFF',1,'a'),('a',x'FFFFFFFFFFFFFFFF',0,'z');").unwrap();
    for _ in 0..2 {
        let mut store = MetadataStore::open(&paths).unwrap();
        assert_eq!(version(&db), 7);
        let id = |site| PostId {
            site: SiteId::new(site).unwrap(),
            number: u64::MAX,
        };
        let old = store.get_post(&id("a")).unwrap().unwrap();
        assert_eq!(
            old.tags.iter().map(|t| t.as_str()).collect::<Vec<_>>(),
            ["z", "a", "z"]
        );
        assert!(old.tags.iter().all(|t| t.category.is_none()));
        assert_eq!(old.media, MediaMetadata::default());
        assert_eq!(old.preview_url(), Some("small"));
        assert_eq!(old.download_url(), Ok("full"));
        assert_eq!(old.rating, Rating::General);
        assert_eq!(
            store.get_post(&id("b")).unwrap().unwrap().rating,
            Rating::Safe
        );
    }
}

#[test]
fn existing_v2_metadata_survives_bookmark_migration() {
    use booru_core::{MediaFormat, MediaKind, PostId, SiteId, TagCategory};
    let root = tempfile::tempdir().unwrap();
    let paths = paths(&root);
    fs::create_dir(paths.data_dir()).unwrap();
    let db = Connection::open(paths.metadata_file()).unwrap();
    db.execute_batch(include_str!("../migrations/001_initial.sql"))
        .unwrap();
    db.execute_batch(include_str!("../migrations/002_post_metadata.sql"))
        .unwrap();
    db.execute_batch(
        "PRAGMA user_version=2;
         INSERT INTO posts(site,number,rating,original_url,width,height,size_bytes,format,media_kind)
         VALUES('a',x'FFFFFFFFFFFFFFFF','safe','original',42,17,x'FFFFFFFFFFFFFFFF','gif','animation');
         INSERT INTO post_tags VALUES('a',x'FFFFFFFFFFFFFFFF',0,'same','artist'),
                                     ('a',x'FFFFFFFFFFFFFFFF',1,'same','other:factory');",
    ).unwrap();
    let mut store = MetadataStore::open(&paths).unwrap();
    let id = PostId {
        site: SiteId::new("a").unwrap(),
        number: u64::MAX,
    };
    let post = store.get_post(&id).unwrap().unwrap();
    assert_eq!(version(&db), 7);
    assert_eq!(post.download_url(), Ok("original"));
    assert_eq!(post.media.width, Some(42));
    assert_eq!(post.media.height, Some(17));
    assert_eq!(post.media.size_bytes, Some(u64::MAX));
    assert_eq!(post.media.format, Some(MediaFormat::Gif));
    assert_eq!(post.media.kind, Some(MediaKind::Animation));
    assert_eq!(post.tags[0].category, Some(TagCategory::Artist));
    assert_eq!(
        post.tags[1].category,
        Some(TagCategory::Other("factory".into()))
    );
    assert!(
        store
            .bookmark_list(booru_storage::BookmarkView::All, |_| Default::default())
            .unwrap()
            .is_empty()
    );
}
#[test]
fn upgrade_preserves_a_private_v3_copy() {
    let root = tempfile::tempdir().unwrap();
    let p = paths(&root);
    fs::create_dir_all(p.data_dir()).unwrap();
    let db = Connection::open(p.metadata_file()).unwrap();
    db.execute_batch(concat!(
        include_str!("../migrations/001_initial.sql"),
        include_str!("../migrations/002_post_metadata.sql"),
        include_str!("../migrations/003_bookmarks.sql"),
        "PRAGMA user_version=3;"
    ))
    .unwrap();
    drop(db);
    MetadataStore::open(&p).unwrap();
    let old = Connection::open(p.data_dir().join("metadata-v3.sqlite3")).unwrap();
    assert_eq!(version(&old), 3);
    assert_eq!(version(&Connection::open(p.metadata_file()).unwrap()), 7);
}

#[test]
fn existing_folder_rules_enable_automatic_saving_once() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(&root);
    fs::create_dir_all(paths.data_dir()).unwrap();
    let db = Connection::open(paths.metadata_file()).unwrap();
    db.execute_batch(concat!(
        include_str!("../migrations/001_initial.sql"),
        include_str!("../migrations/002_post_metadata.sql"),
        include_str!("../migrations/003_bookmarks.sql"),
        include_str!("../migrations/004_bookmark_order.sql"),
        include_str!("../migrations/005_bookmark_auto_add.sql"),
        "PRAGMA user_version=5;"
    ))
    .unwrap();
    let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    db.execute(
        "INSERT INTO bookmark_folders(id,name,position) VALUES (?1,'Existing',0)",
        [id],
    )
    .unwrap();
    db.execute(
        "INSERT INTO bookmark_rules(folder,site,tag) VALUES (?1,'','existing_tag')",
        [id],
    )
    .unwrap();
    drop(db);

    let store = MetadataStore::open(&paths).unwrap();
    let folder = booru_core::BookmarkFolderId::parse(id).unwrap();
    assert_eq!(store.bookmark_auto_add_folders().unwrap(), [folder]);
    assert_eq!(
        store.bookmark_rules().unwrap()[0].tag.as_str(),
        "existing_tag"
    );
    store.set_bookmark_auto_add(folder, false).unwrap();
    drop(store);

    let store = MetadataStore::open(&paths).unwrap();
    assert!(store.bookmark_auto_add_folders().unwrap().is_empty());
}

#[test]
fn existing_v6_posts_are_available_for_explicit_import() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(&root);
    fs::create_dir(paths.data_dir()).unwrap();
    let conn = Connection::open(paths.metadata_file()).unwrap();
    conn.execute_batch(concat!(
        include_str!("../migrations/001_initial.sql"),
        include_str!("../migrations/002_post_metadata.sql"),
        include_str!("../migrations/003_bookmarks.sql"),
        include_str!("../migrations/004_bookmark_order.sql"),
        include_str!("../migrations/005_bookmark_auto_add.sql"),
        include_str!("../migrations/006_bookmark_auto_add_default.sql"),
        "PRAGMA user_version=6;
         INSERT INTO posts(site,number,rating) VALUES ('gelbooru',x'FFFFFFFFFFFFFFFF','safe');"
    ))
    .unwrap();
    let mut store = MetadataStore::open(&paths).unwrap();
    assert_eq!(version(&conn), 7);
    let id = booru_core::PostId {
        site: booru_core::SiteId::new("gelbooru").unwrap(),
        number: u64::MAX,
    };
    assert!(store.get_post(&id).unwrap().is_some());
    assert!(
        store
            .local_media_page("", None, 10, |_| Default::default())
            .unwrap()
            .is_empty()
    );
}
