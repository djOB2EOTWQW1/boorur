use booru_core::{Post, PostId, Rating, RatingSelection, SiteId, Tag};
use booru_storage::{AppPaths, BookmarkView, MetadataStore};

fn paths(root: &tempfile::TempDir) -> AppPaths {
    AppPaths::new(
        root.path().join("config"),
        root.path().join("data"),
        root.path().join("cache"),
    )
}

fn post(site: &str, rating: Rating) -> Post {
    Post::new(
        PostId {
            site: SiteId::new(site).unwrap(),
            number: u64::MAX,
        },
        ["one", "two", "one"]
            .map(|tag| Tag::new(tag).unwrap())
            .to_vec(),
        rating,
        Some("https://example.invalid/preview?private".into()),
        Some("https://example.invalid/original?private".into()),
    )
}

// A synthetic 1×1 GIF header and image.
const PREVIEW: &[u8] = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff!\xf9\x04\x00\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";

fn defaults(_: &SiteId) -> RatingSelection {
    RatingSelection::Default
}

#[test]
fn nested_membership_survives_restart_and_folder_deletion() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(&root);
    let mut store = MetadataStore::open(&paths).unwrap();
    let parent = store.create_bookmark_folder(None, "Parent").unwrap();
    let child = store
        .create_bookmark_folder(Some(parent), "日本語")
        .unwrap();
    assert!(store.bookmark_auto_add_folders().unwrap().contains(&child));
    store.set_bookmark_auto_add(parent, false).unwrap();
    let post = post("a", Rating::Safe);
    assert!(store.move_bookmark_folder(parent, Some(child), 0).is_err());
    assert!(
        store
            .save_bookmark(&post, &[parent, child], Some(PREVIEW))
            .unwrap()
    );
    assert!(!store.save_bookmark(&post, &[parent, child], None).unwrap());
    store.set_bookmark_cover(child, Some(&post.id)).unwrap();
    let mut cache = booru_storage::CacheStore::open(&paths, Default::default()).unwrap();
    cache.put_thumbnail(&post.id, "preview", PREVIEW).unwrap();
    assert_eq!(cache.clear().unwrap(), 1);
    drop(cache);
    drop(store);
    let mut store = MetadataStore::open(&paths).unwrap();
    assert_eq!(store.bookmark_auto_add_folders().unwrap(), [child]);
    assert!(
        store
            .bookmark_list(BookmarkView::Unsorted, defaults)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store
            .bookmark_cover(child, defaults)
            .unwrap()
            .unwrap()
            .bytes,
        PREVIEW
    );
    assert_eq!(
        store
            .bookmark_list(BookmarkView::All, defaults)
            .unwrap()
            .len(),
        1
    );
    store.delete_bookmark_folder(parent).unwrap();
    assert_eq!(store.bookmark_folders().unwrap()[0].parent, None);
    assert_eq!(
        store
            .bookmark_list(BookmarkView::Folder(child), defaults)
            .unwrap()
            .len(),
        1
    );
    store.delete_bookmark_folder(child).unwrap();
    assert!(store.bookmark_auto_add_folders().unwrap().is_empty());
    let unsorted = store
        .bookmark_list(BookmarkView::Unsorted, defaults)
        .unwrap();
    assert_eq!(
        unsorted[0]
            .tags
            .iter()
            .map(|tag| tag.as_str())
            .collect::<Vec<_>>(),
        ["one", "two", "one"]
    );
    assert_eq!(
        store
            .bookmark_thumbnail(&post.id, defaults)
            .unwrap()
            .unwrap()
            .bytes,
        PREVIEW
    );
}

#[test]
fn invalid_preview_or_missing_folder_rolls_back_and_site_policy_applies_to_media() {
    let root = tempfile::tempdir().unwrap();
    let mut store = MetadataStore::open(&paths(&root)).unwrap();
    let folder = store.create_bookmark_folder(None, "Art").unwrap();
    let a = post("a", Rating::Explicit);
    let b = post("b", Rating::Safe);
    assert!(store.save_bookmark(&b, &[folder], Some(b"<html>")).is_err());
    assert!(
        store
            .bookmark_list(BookmarkView::All, defaults)
            .unwrap()
            .is_empty()
    );
    let missing = booru_core::BookmarkFolderId::parse("00000000000000000000000000000000").unwrap();
    assert!(
        store
            .save_bookmark(&b, &[folder, missing], Some(PREVIEW))
            .is_err()
    );
    assert!(
        store
            .bookmark_list(BookmarkView::All, defaults)
            .unwrap()
            .is_empty()
    );
    store.save_bookmark(&a, &[folder], Some(PREVIEW)).unwrap();
    store.save_bookmark(&b, &[folder], None).unwrap();
    store.set_bookmark_cover(folder, Some(&a.id)).unwrap();
    let policy = |site: &SiteId| {
        if site == &a.id.site {
            RatingSelection::Explicit([Rating::Explicit].into())
        } else {
            RatingSelection::Explicit(Default::default())
        }
    };
    assert!(store.bookmark_cover(folder, defaults).unwrap().is_none());
    assert!(store.bookmark_thumbnail(&a.id, defaults).unwrap().is_none());
    assert_eq!(
        store.bookmark_cover(folder, policy).unwrap().unwrap().bytes,
        PREVIEW
    );
    assert_eq!(
        store.bookmark_list(BookmarkView::All, policy).unwrap()[0].id,
        a.id
    );
    assert!(store.bookmark_thumbnail(&b.id, defaults).unwrap().is_none());
}

#[test]
fn export_restores_order_bytes_and_rules_without_replacing_existing_posts() {
    use booru_core::BookmarkRule;
    let root = tempfile::tempdir().unwrap();
    let mut origin = MetadataStore::open(&paths(&root)).unwrap();
    let folder = origin.create_bookmark_folder(None, "日本語").unwrap();
    let nested = origin
        .create_bookmark_folder(Some(folder), "Nested")
        .unwrap();
    let a = post("a", Rating::Safe);
    let b = post("b", Rating::General);
    origin.save_bookmark(&a, &[nested], Some(PREVIEW)).unwrap();
    origin.save_bookmark(&b, &[nested, folder], None).unwrap();
    origin
        .reorder_bookmark(&b.id, BookmarkView::Folder(nested), 0)
        .unwrap();
    origin.set_bookmark_cover(nested, Some(&a.id)).unwrap();
    origin
        .set_bookmark_rule(
            &BookmarkRule {
                folder: nested,
                site: Some(a.id.site.clone()),
                tag: Tag::new("one").unwrap(),
            },
            true,
        )
        .unwrap();
    let file = root.path().join("export.json");
    origin.export_bookmarks(&file).unwrap();
    let data = std::fs::read_to_string(&file).unwrap();
    assert!(data.contains("18446744073709551615"));
    assert!(!data.contains("example.invalid"));
    assert!(origin.export_bookmarks(&file).is_err());
    let other = tempfile::tempdir().unwrap();
    let mut target = MetadataStore::open(&paths(&other)).unwrap();
    target.import_bookmarks(&file).unwrap();
    target.import_bookmarks(&file).unwrap();
    assert_eq!(
        target.bookmark_folders().unwrap(),
        origin.bookmark_folders().unwrap()
    );
    assert_eq!(
        target.bookmark_rules().unwrap(),
        origin.bookmark_rules().unwrap()
    );
    let ids = target
        .bookmark_list(BookmarkView::Folder(nested), defaults)
        .unwrap()
        .into_iter()
        .map(|post| post.id)
        .collect::<Vec<_>>();
    assert_eq!(ids, [b.id.clone(), a.id.clone()]);
    assert_eq!(
        target
            .bookmark_cover(nested, defaults)
            .unwrap()
            .unwrap()
            .bytes,
        PREVIEW
    );

    let filled = tempfile::tempdir().unwrap();
    let mut target = MetadataStore::open(&paths(&filled)).unwrap();
    let existing = post("a", Rating::Explicit);
    target.save_bookmark(&existing, &[], None).unwrap();
    target.import_bookmarks(&file).unwrap();
    assert!(
        target
            .bookmark_thumbnail(&existing.id, defaults)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        target
            .bookmark_list(BookmarkView::Folder(nested), defaults)
            .unwrap()[0]
            .id,
        b.id
    );
    let explicit = |_: &SiteId| RatingSelection::Explicit([Rating::Explicit].into());
    assert!(
        target
            .bookmark_thumbnail(&existing.id, explicit)
            .unwrap()
            .is_none()
    );
}

#[test]
fn malformed_exchange_and_failed_write_leave_destination_intact() {
    let root = tempfile::tempdir().unwrap();
    let src = tempfile::tempdir().unwrap();
    let mut origin = MetadataStore::open(&paths(&src)).unwrap();
    let parent = origin.create_bookmark_folder(None, "Parent").unwrap();
    let child = origin
        .create_bookmark_folder(Some(parent), "Child")
        .unwrap();
    let a = post("a", Rating::Safe);
    origin.save_bookmark(&a, &[child], Some(PREVIEW)).unwrap();
    let file = src.path().join("export.json");
    origin.export_bookmarks(&file).unwrap();
    let corrupted = src.path().join("corrupted.json");
    let mut data: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let parent_record = data["folders"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|f| f["id"] == parent.to_string())
        .unwrap();
    parent_record["parent"] = child.to_string().into();
    std::fs::write(&corrupted, serde_json::to_vec(&data).unwrap()).unwrap();
    let paths = paths(&root);
    let mut target = MetadataStore::open(&paths).unwrap();
    let kept = target.create_bookmark_folder(None, "Keep").unwrap();
    assert!(target.import_bookmarks(&corrupted).is_err());
    let conn = rusqlite::Connection::open(paths.metadata_file()).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER reject_member BEFORE INSERT ON bookmark_members
                        BEGIN SELECT RAISE(ABORT, 'test'); END;",
    )
    .unwrap();
    assert!(target.import_bookmarks(&file).is_err());
    assert_eq!(
        target
            .bookmark_folders()
            .unwrap()
            .into_iter()
            .map(|f| f.id)
            .collect::<Vec<_>>(),
        [kept]
    );
    assert!(
        target
            .bookmark_list(BookmarkView::All, defaults)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn moving_a_bookmark_preserves_other_links_and_clears_the_previous_cover() {
    let root = tempfile::tempdir().unwrap();
    let mut store = MetadataStore::open(&paths(&root)).unwrap();
    let source = store.create_bookmark_folder(None, "Source").unwrap();
    let target = store.create_bookmark_folder(None, "Target").unwrap();
    let other = store.create_bookmark_folder(None, "Other").unwrap();
    let a = post("a", Rating::Safe);
    let b = post("b", Rating::Safe);
    store
        .save_bookmark(&a, &[source, other], Some(PREVIEW))
        .unwrap();
    store.save_bookmark(&b, &[target], None).unwrap();
    store.set_bookmark_cover(source, Some(&a.id)).unwrap();
    store
        .move_bookmark(&a.id, Some(source), Some(target), 0)
        .unwrap();
    assert!(store.bookmark_cover(source, defaults).unwrap().is_none());
    assert_eq!(
        store
            .bookmark_list(BookmarkView::Folder(target), defaults)
            .unwrap()[0]
            .id,
        a.id
    );
    assert_eq!(
        store
            .bookmark_list(BookmarkView::Folder(other), defaults)
            .unwrap()[0]
            .id,
        a.id
    );
    let missing = booru_core::BookmarkFolderId::parse("00000000000000000000000000000000").unwrap();
    assert!(
        store
            .move_bookmark(&a.id, Some(target), Some(missing), 0)
            .is_err()
    );
    assert_eq!(
        store
            .bookmark_list(BookmarkView::Folder(target), defaults)
            .unwrap()[0]
            .id,
        a.id
    );
    store.move_bookmark(&a.id, Some(target), None, 0).unwrap();
    assert!(
        store
            .bookmark_list(BookmarkView::Unsorted, defaults)
            .unwrap()
            .is_empty()
    );
    store.move_bookmark(&a.id, Some(other), None, 0).unwrap();
    assert_eq!(
        store
            .bookmark_list(BookmarkView::Unsorted, defaults)
            .unwrap()[0]
            .id,
        a.id
    );
}

#[test]
fn explicit_resave_updates_rating_before_the_thumbnail_can_be_read() {
    let root = tempfile::tempdir().unwrap();
    let mut store = MetadataStore::open(&paths(&root)).unwrap();
    let safe = post("a", Rating::Safe);
    let explicit = post("a", Rating::Explicit);
    store.save_bookmark(&safe, &[], Some(PREVIEW)).unwrap();
    assert!(!store.save_bookmark(&explicit, &[], Some(PREVIEW)).unwrap());
    assert!(
        store
            .bookmark_list(BookmarkView::All, defaults)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .bookmark_thumbnail(&explicit.id, defaults)
            .unwrap()
            .is_none()
    );
    store.save_bookmark(&safe, &[], None).unwrap();
    assert!(
        store
            .bookmark_thumbnail(&safe.id, defaults)
            .unwrap()
            .is_none()
    );
}

#[test]
fn reorder_in_unsorted_uses_visible_positions_and_preserves_sorted_slots() {
    let root = tempfile::tempdir().unwrap();
    let mut store = MetadataStore::open(&paths(&root)).unwrap();
    let folder = store.create_bookmark_folder(None, "Folder").unwrap();
    let sorted = post("sorted", Rating::Safe);
    let first = post("first", Rating::Safe);
    let moved = post("moved", Rating::Safe);
    store.save_bookmark(&sorted, &[folder], None).unwrap();
    store.save_bookmark(&first, &[], None).unwrap();
    store.save_bookmark(&moved, &[folder], None).unwrap();
    store
        .move_bookmark(&moved.id, Some(folder), None, 1)
        .unwrap();
    let ids = |view| {
        store
            .bookmark_list(view, defaults)
            .unwrap()
            .into_iter()
            .map(|p| p.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids(BookmarkView::Unsorted),
        [first.id.clone(), moved.id.clone()]
    );
    assert_eq!(ids(BookmarkView::All), [sorted.id, first.id, moved.id]);
}

#[test]
#[ignore = "large local exchange probe"]
fn round_trip_library_larger_than_256_mib() {
    let from = tempfile::tempdir().unwrap();
    let dest = tempfile::tempdir().unwrap();
    let mut origin = MetadataStore::open(&paths(&from)).unwrap();
    use booru_core::MAX_THUMBNAIL_BYTES;
    let mut bytes = PREVIEW.to_vec();
    bytes.resize(MAX_THUMBNAIL_BYTES, 0);
    let site = SiteId::new("synthetic").unwrap();
    for number in 0..25 {
        let post = Post::new(
            PostId {
                site: site.clone(),
                number,
            },
            vec![],
            Rating::Safe,
            None,
            None,
        );
        origin.save_bookmark(&post, &[], Some(&bytes)).unwrap();
    }
    let file = from.path().join("large.json");
    origin.export_bookmarks(&file).unwrap();
    assert!(std::fs::metadata(&file).unwrap().len() > 256 * 1024 * 1024);
    let mut copy = MetadataStore::open(&paths(&dest)).unwrap();
    copy.import_bookmarks(&file).unwrap();
    let posts = copy
        .bookmark_list(BookmarkView::All, |_| RatingSelection::Default)
        .unwrap();
    assert_eq!(posts.len(), 25);
    for post in posts {
        assert_eq!(
            copy.bookmark_thumbnail(&post.id, |_| RatingSelection::Default)
                .unwrap()
                .unwrap()
                .bytes,
            bytes
        );
    }
}
#[test]
fn draft_folders_are_atomic_and_added_order_is_stable() {
    let root = tempfile::tempdir().unwrap();
    let mut s = MetadataStore::open(&paths(&root)).unwrap();
    let a = post("a", Rating::Safe);
    let b = post("b", Rating::Safe);
    let c = post("c", Rating::Explicit);
    assert!(
        s.save_bookmark_draft(&a, &[], &["Test".into(), " ".into()], None)
            .is_err()
    );
    assert!(s.bookmark_folders().unwrap().is_empty());
    s.save_bookmark_draft(&a, &[], &["Test".into()], None)
        .unwrap();
    let folders = s.bookmark_memberships(&a.id).unwrap();
    assert_eq!(folders.len(), 1);
    s.save_bookmark(&c, &[], None).unwrap();
    s.save_bookmark(&b, &[], None).unwrap();
    s.place_relative(&b.id, BookmarkView::All, &a.id).unwrap();
    s.save_bookmark(&a, &folders, None).unwrap();
    assert_eq!(
        s.bookmark_list(BookmarkView::All, defaults).unwrap()[0].id,
        b.id
    );
    assert_eq!(
        s.bookmark_page(
            BookmarkView::All,
            |_| RatingSelection::Explicit([Rating::Safe, Rating::Explicit].into()),
            true,
            "",
            0,
            3
        )
        .unwrap()
        .0
        .into_iter()
        .map(|p| p.id)
        .collect::<Vec<_>>(),
        [b.id, c.id, a.id]
    );
}

#[test]
fn revoked_commit_rolls_back_the_draft_and_media() {
    let root = tempfile::tempdir().unwrap();
    let mut db = MetadataStore::open(&paths(&root)).unwrap();
    let p = post("a", Rating::Safe);
    let result = db.save_bookmark_checked(&p, &[], &["Draft".into()], Some(PREVIEW), || None::<()>);
    assert!(matches!(result, Err(booru_storage::BookmarkError::Revoked)));
    assert!(db.bookmark_folders().unwrap().is_empty());
    assert!(
        db.bookmark_list(BookmarkView::All, defaults)
            .unwrap()
            .is_empty()
    );
    assert!(db.bookmark_thumbnail(&p.id, defaults).unwrap().is_none());
}
#[test]
fn local_page_filters_before_offset_and_reads_only_returned_metadata() {
    let root = tempfile::tempdir().unwrap();
    let p = paths(&root);
    let mut db = MetadataStore::open(&p).unwrap();
    let mut item = post("a", Rating::Safe);
    for n in 0..203 {
        item.id.number = n;
        item.rating = if n == 201 {
            Rating::Explicit
        } else {
            Rating::Safe
        };
        db.save_bookmark(&item, &[], None).unwrap();
    }
    rusqlite::Connection::open(p.metadata_file())
        .unwrap()
        .execute(
            "UPDATE bookmark_posts SET metadata='bad' WHERE position=0",
            [],
        )
        .unwrap();
    let (rows, total) = db
        .bookmark_page(BookmarkView::All, defaults, true, "", 0, 200)
        .unwrap();
    assert_eq!(total, 202);
    assert_eq!(rows.len(), 200);
    assert_eq!(rows[0].id.number, 202);
    assert_eq!(rows[199].id.number, 2);
    assert!(db.bookmark_allowed(&item.id, defaults).unwrap());
    let (rows, total) = db
        .bookmark_page(BookmarkView::All, defaults, false, "", 1, 1)
        .unwrap();
    assert_eq!((rows[0].id.number, total), (1, 202));
}

#[test]
fn bulk_removal_rolls_back_and_keeps_originals_and_other_memberships() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(&root);
    let mut store = MetadataStore::open(&paths).unwrap();
    let source = store.create_bookmark_folder(None, "Source").unwrap();
    let other = store.create_bookmark_folder(None, "Other").unwrap();
    let a = post("a", Rating::Safe);
    let b = post("b", Rating::Safe);
    let hidden = post("hidden", Rating::Explicit);
    store
        .save_bookmark(&a, &[source, other], Some(PREVIEW))
        .unwrap();
    store.save_bookmark(&b, &[source], Some(PREVIEW)).unwrap();
    store.save_bookmark(&hidden, &[source], None).unwrap();
    store.set_bookmark_cover(source, Some(&a.id)).unwrap();
    store.set_bookmark_cover(other, Some(&a.id)).unwrap();
    store.save_post(&a).unwrap();
    let original = root.path().join("original.gif");
    std::fs::write(&original, PREVIEW).unwrap();

    let scope = BookmarkView::Folder(source);
    let keys = store.bookmark_keys(scope, defaults, "one").unwrap();
    assert_eq!(keys, [a.id.clone(), b.id.clone()]);
    assert!(matches!(
        store.remove_bookmarks_checked(scope, defaults, "one", &keys, true, || None::<()>),
        Err(booru_storage::BookmarkError::Revoked)
    ));
    let db = rusqlite::Connection::open(paths.metadata_file()).unwrap();
    db.execute_batch(
        "CREATE TRIGGER reject_b BEFORE DELETE ON bookmark_members WHEN OLD.site='b'
         BEGIN SELECT RAISE(ABORT, 'test IO failure'); END;",
    )
    .unwrap();
    assert!(matches!(
        store.remove_bookmarks_checked(scope, defaults, "one", &keys, true, || Some(())),
        Err(booru_storage::BookmarkError::Sqlite(_))
    ));
    assert_eq!(store.bookmark_keys(scope, defaults, "").unwrap(), keys);
    assert!(store.bookmark_cover(source, defaults).unwrap().is_some());
    db.execute_batch("DROP TRIGGER reject_b").unwrap();

    store
        .remove_bookmarks_checked(scope, defaults, "one", &keys, true, || Some(()))
        .unwrap();
    assert!(store.bookmark_keys(scope, defaults, "").unwrap().is_empty());
    assert_eq!(store.bookmark_memberships(&a.id).unwrap(), [other]);
    assert!(store.bookmark_cover(source, defaults).unwrap().is_none());
    assert!(store.bookmark_cover(other, defaults).unwrap().is_some());
    assert_eq!(
        store
            .bookmark_keys(BookmarkView::Unsorted, defaults, "")
            .unwrap(),
        std::slice::from_ref(&b.id)
    );
    assert!(store.bookmark_thumbnail(&a.id, defaults).unwrap().is_some());

    store
        .remove_bookmarks_checked(BookmarkView::All, defaults, "", &keys, false, || Some(()))
        .unwrap();
    drop(store);
    let mut store = MetadataStore::open(&paths).unwrap();
    assert!(
        store
            .bookmark_keys(BookmarkView::All, defaults, "")
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store
            .bookmark_keys(
                scope,
                |_| RatingSelection::Explicit([Rating::Explicit].into()),
                ""
            )
            .unwrap(),
        [hidden.id]
    );
    assert!(store.bookmark_memberships(&a.id).unwrap().is_empty());
    assert!(store.bookmark_cover(other, defaults).unwrap().is_none());
    assert!(store.get_post(&a.id).unwrap().is_some());
    assert_eq!(std::fs::read(original).unwrap(), PREVIEW);
}
