#![cfg(any(target_os = "linux", windows))]

use booru_core::{Post, PostId, Rating, RatingSelection, SiteId, Tag};
use booru_storage::{AppPaths, FileStore, MetadataStore};
use rusqlite::Connection;

fn post(site: &str, rating: Rating) -> Post {
    Post::new(
        PostId {
            site: SiteId::new(site).unwrap(),
            number: u64::MAX,
        },
        vec![Tag::new("blue_sky").unwrap()],
        rating,
        None,
        None,
    )
}

#[test]
fn registrations_are_atomic_idempotent_and_keep_copies_and_sites_distinct() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(
        dir.path().join("config"),
        dir.path().join("data"),
        dir.path().join("cache"),
    );
    let files = FileStore::in_directory(dir.path().join("Медиа"));
    let mut store = MetadataStore::open(&paths).unwrap();
    let dan = post("danbooru", Rating::General);
    let gel = post("gelbooru", Rating::Explicit);
    let first = files.save(&dan.id, Some("png"), b"one".as_slice()).unwrap();
    let second = files.save(&dan.id, Some("png"), b"two".as_slice()).unwrap();
    let third = files
        .save(&gel.id, Some("png"), b"three".as_slice())
        .unwrap();

    let connection = Connection::open(paths.metadata_file()).unwrap();
    connection.execute_batch("CREATE TRIGGER reject_media BEFORE INSERT ON local_media BEGIN SELECT RAISE(ABORT, 'test'); END;").unwrap();
    assert!(store.record_local_media(&dan, &first).is_err());
    assert!(store.get_post(&dan.id).unwrap().is_none());
    connection
        .execute_batch("DROP TRIGGER reject_media")
        .unwrap();

    for file in [&first, &second, &first] {
        store.record_local_media(&dan, file).unwrap();
    }
    store.record_local_media(&gel, &third).unwrap();
    drop(store);
    let mut store = MetadataStore::open(&paths).unwrap();
    let by_tag = store
        .local_media_page("BLUE_SKY", None, 2, |_| RatingSelection::default())
        .unwrap();
    assert_eq!(by_tag.len(), 2);
    assert_eq!(by_tag[0].file.path, second.path.canonicalize().unwrap());
    assert_eq!(by_tag[1].file.path, first.path.canonicalize().unwrap());
    assert_eq!(by_tag[0].post.id, dan.id);
    let by_name = store
        .local_media_page("gelbooru", None, 10, |_| {
            RatingSelection::Explicit([Rating::Explicit].into())
        })
        .unwrap();
    assert_eq!(by_name.len(), 1);
    assert_eq!(by_name[0].post.id, gel.id);
}

#[test]
fn explicit_binding_rejects_replaced_candidates_and_conflicting_assignments() {
    use booru_storage::LocalMediaFile;
    use std::fs;

    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(
        dir.path().join("config"),
        dir.path().join("data"),
        dir.path().join("cache"),
    );
    let mut store = MetadataStore::open(&paths).unwrap();
    let dan = post("danbooru", Rating::General);
    let gel = post("gelbooru", Rating::Safe);
    store.save_post(&dan).unwrap();
    store.save_post(&gel).unwrap();

    let path = dir.path().join("старый.png");
    fs::write(&path, "original").unwrap();
    let selected = LocalMediaFile::capture(path.clone(), &fs::File::open(&path).unwrap()).unwrap();
    let replacement = dir.path().join("new.png");
    fs::write(&replacement, "replaced").unwrap();
    fs::remove_file(&path).unwrap();
    fs::rename(replacement, &path).unwrap();
    assert!(
        store
            .import_local_media(&[(dan.id.clone(), selected)], |_| Default::default())
            .is_err()
    );

    let confirmed = LocalMediaFile::capture(path.clone(), &fs::File::open(&path).unwrap()).unwrap();
    assert_eq!(
        store
            .import_local_media(
                &[(dan.id.clone(), confirmed.clone())],
                |_| Default::default()
            )
            .unwrap(),
        1
    );
    assert!(
        store
            .import_local_media(&[(gel.id, confirmed)], |_| Default::default())
            .is_err()
    );
    let saved = store
        .local_media_page("старый", None, 10, |_| Default::default())
        .unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].post.id, dan.id);
}

#[test]
fn removal_checks_the_entire_selection_and_keeps_files_and_post_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(
        dir.path().join("config"),
        dir.path().join("data"),
        dir.path().join("cache"),
    );
    let files = FileStore::in_directory(dir.path().join("Медиа"));
    let mut store = MetadataStore::open(&paths).unwrap();
    let dan = post("danbooru", Rating::General);
    let gel = post("gelbooru", Rating::Safe);
    let first = files.save(&dan.id, Some("png"), b"one".as_slice()).unwrap();
    let second = files.save(&gel.id, Some("png"), b"two".as_slice()).unwrap();
    store.record_local_media(&dan, &first).unwrap();
    store.record_local_media(&gel, &second).unwrap();
    let all = |_: &SiteId| RatingSelection::default();
    let entries = store.local_media_page("", None, 50, all).unwrap();
    let denied = |site: &SiteId| {
        if site == &dan.id.site {
            RatingSelection::Explicit(Default::default())
        } else {
            RatingSelection::default()
        }
    };
    assert!(store.remove_local_media(&entries, denied, || true).is_err());
    assert!(store.remove_local_media(&entries, all, || false).is_err());
    assert_eq!(store.local_media_page("", None, 50, all).unwrap().len(), 2);
    std::fs::remove_file(&second.path).unwrap();
    store.remove_local_media(&entries, all, || true).unwrap();
    assert!(
        store
            .local_media_page("", None, 50, all)
            .unwrap()
            .is_empty()
    );
    assert_eq!(std::fs::read(first.path).unwrap(), b"one");
    assert!(store.get_post(&dan.id).unwrap().is_some());
    assert!(store.get_post(&gel.id).unwrap().is_some());
    assert!(
        store
            .remove_local_media(&entries, all, || panic!("stale entry"))
            .is_err()
    );
}
