use booru_core::{Post, PostId, Rating, SiteId, Tag};
use booru_storage::{AppPaths, MetadataStore, StorageError};
use rusqlite::Connection;

fn paths(root: &tempfile::TempDir) -> AppPaths {
    AppPaths::new(
        root.path().join("config"),
        root.path().join("data"),
        root.path().join("cache"),
    )
}

fn post(
    site: &str,
    number: u64,
    rating: Rating,
    tags: &[&str],
    preview: Option<&str>,
    original: Option<&str>,
) -> Post {
    Post::new(
        PostId {
            site: SiteId::new(site).unwrap(),
            number,
        },
        tags.iter().map(|name| Tag::new(name).unwrap()).collect(),
        rating,
        preview.map(str::to_owned),
        original.map(str::to_owned),
    )
}

#[test]
fn round_trip_after_reopen_preserves_every_field_and_site_identity() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(&root);
    let posts = [
        post(
            "danbooru",
            u64::MAX,
            Rating::General,
            &["z", "ёж", "z"],
            Some("thumb"),
            None,
        ),
        post("yande.re", u64::MAX, Rating::Safe, &[], None, Some("full")),
        post("danbooru", 0, Rating::Explicit, &[], None, None),
        post(
            "danbooru",
            1,
            Rating::Sensitive,
            &["x"],
            Some("preview"),
            Some("original"),
        ),
        post(
            "custom",
            123,
            Rating::Questionable,
            &["custom_tag"],
            None,
            None,
        ),
    ];
    let mut store = MetadataStore::open(&paths).unwrap();
    for post in &posts {
        assert_eq!(store.get_post(&post.id).unwrap(), None);
        store.save_post(post).unwrap();
    }
    drop(store);
    let mut store = MetadataStore::open(&paths).unwrap();
    for post in posts {
        assert_eq!(store.get_post(&post.id).unwrap(), Some(post));
    }
}

#[test]
fn update_replaces_tags_and_nullable_links_and_preserves_the_other_site() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(&root);
    let mut store = MetadataStore::open(&paths).unwrap();
    let original = post(
        "a",
        9,
        Rating::Explicit,
        &["old", "old"],
        Some("thumbnail"),
        Some("original"),
    );
    let neighbor = post("b", 9, Rating::General, &["neighbor"], None, None);
    store.save_post(&original).unwrap();
    store.save_post(&neighbor).unwrap();
    let updated = post("a", 9, Rating::Safe, &[], None, None);
    store.save_post(&updated).unwrap();
    drop(store);
    let mut store = MetadataStore::open(&paths).unwrap();
    assert_eq!(store.get_post(&updated.id).unwrap(), Some(updated));
    assert_eq!(store.get_post(&neighbor.id).unwrap(), Some(neighbor));
}

#[test]
fn failure_on_second_tag_rolls_back_all_changes() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(&root);
    let mut store = MetadataStore::open(&paths).unwrap();
    let original = post(
        "a",
        17,
        Rating::Safe,
        &["first", "first", "last"],
        Some("before"),
        None,
    );
    store.save_post(&original).unwrap();
    let conn = Connection::open(paths.metadata_file()).unwrap();
    // Insert an orphan from the second tag to exercise foreign_keys on the store's connection.
    conn.execute_batch(
        "CREATE TRIGGER fail_second_tag AFTER INSERT ON post_tags WHEN NEW.position = 1 BEGIN
             INSERT INTO post_tags (site, number, position, tag) VALUES ('missing', NEW.number, 0, 'orphan');
         END;",
    ).unwrap();
    let updated = post(
        "a",
        17,
        Rating::Explicit,
        &["new", "another"],
        None,
        Some("after"),
    );
    let error = store.save_post(&updated).unwrap_err();
    assert!(
        matches!(error, StorageError::Sqlite(e) if e.sqlite_error().is_some_and(|code|
        code.extended_code.get() == rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY))
    );
    drop(store);
    let mut store = MetadataStore::open(&paths).unwrap();
    assert_eq!(store.get_post(&original.id).unwrap(), Some(original));
}

#[test]
fn schema_requires_an_eight_byte_blob_and_a_domain_rating() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(&root);
    let mut store = MetadataStore::open(&paths).unwrap();
    let number = 0x0123_4567_89ab_cdef;
    store
        .save_post(&post("a", number, Rating::Safe, &[], None, None))
        .unwrap();
    let conn = Connection::open(paths.metadata_file()).unwrap();
    let stored: Vec<u8> = conn
        .query_row("SELECT number FROM posts", [], |row| row.get(0))
        .unwrap();
    assert_eq!(stored, number.to_be_bytes());
    for sql in [
        "INSERT INTO posts(site, number, rating) VALUES ('b', '12345678', 'safe')",
        "INSERT INTO posts(site, number, rating) VALUES ('b', zeroblob(7), 'safe')",
        "INSERT INTO posts(site, number, rating) VALUES ('b', zeroblob(8), 'unknown')",
    ] {
        let err = conn.execute(sql, []).unwrap_err();
        assert_eq!(
            err.sqlite_error_code(),
            Some(rusqlite::ErrorCode::ConstraintViolation)
        );
    }
}

#[test]
fn optional_metadata_survives_reopen_and_can_be_cleared() {
    use booru_core::{MediaFormat, MediaKind, MediaMetadata, TagCategory};
    let root = tempfile::tempdir().unwrap();
    let paths = paths(&root);
    let bare = post(
        "a",
        u64::MAX,
        Rating::Safe,
        &["x", "x", "y", "z", "a", "b", "c"],
        None,
        None,
    );
    for (format, kind, size) in [
        (MediaFormat::Jpeg, MediaKind::Image, 0),
        (MediaFormat::WebM, MediaKind::Video, u64::MAX),
        (MediaFormat::Other("png".into()), MediaKind::Animation, 42),
    ] {
        let mut rich = bare.clone();
        rich.media = MediaMetadata {
            width: Some(u32::MAX),
            height: None,
            size_bytes: Some(size),
            format: Some(format),
            kind: Some(kind),
        };
        for (t, c) in rich.tags.iter_mut().zip([
            TagCategory::Artist,
            TagCategory::Other("general".into()),
            TagCategory::General,
            TagCategory::Character,
            TagCategory::Copyright,
            TagCategory::Meta,
        ]) {
            t.category = Some(c);
        }
        MetadataStore::open(&paths)
            .unwrap()
            .save_post(&rich)
            .unwrap();
        let mut store = MetadataStore::open(&paths).unwrap();
        assert_eq!(store.get_post(&bare.id).unwrap(), Some(rich));
        store.save_post(&bare).unwrap();
        assert_eq!(store.get_post(&bare.id).unwrap().as_ref(), Some(&bare));
    }
}
