use booru_core::{Post, PostId, Rating, SiteId};
use booru_storage::{
    AppPaths, CacheKey, CachePolicy, CacheStore, FileStore, MetadataStore, StorageError,
};
use rusqlite::Connection;
use std::{fs, sync::Barrier, thread, time::Duration};
use tempfile::tempdir;

const TTL: Duration = Duration::from_secs(3600);

fn paths(root: &tempfile::TempDir) -> AppPaths {
    AppPaths::new(
        root.path().join("config"),
        root.path().join("data"),
        root.path().join("cache"),
    )
}

fn open(paths: &AppPaths, limit: u64) -> CacheStore {
    CacheStore::open(
        paths,
        CachePolicy {
            max_bytes: limit,
            ..CachePolicy::default()
        },
    )
    .unwrap()
}

fn named(key: &str) -> CacheKey<'_> {
    CacheKey::Named {
        namespace: "test",
        key,
    }
}

fn post(site: &str) -> PostId {
    PostId {
        site: SiteId::new(site).unwrap(),
        number: u64::MAX,
    }
}

#[test]
fn thumbnails_validate_the_url_and_keep_identities_separate_across_reopen() {
    let root = tempdir().unwrap();
    let paths = paths(&root);
    let mut store = open(&paths, u64::MAX);
    assert!(paths.cache_file().is_file());
    assert!(!paths.config_dir().exists());
    assert!(!paths.data_dir().exists());
    let a = post("a");
    let b = post("b");
    let first = CacheKey::Thumbnail {
        post: &a,
        preview_url: "first",
    };
    let changed = CacheKey::Thumbnail {
        post: &a,
        preview_url: "changed",
    };
    let other = CacheKey::Thumbnail {
        post: &b,
        preview_url: "first",
    };
    let number = u64::MAX.to_string();
    let named_a = CacheKey::Named {
        namespace: "a",
        key: &number,
    };
    let named_b = CacheKey::Named {
        namespace: "b",
        key: &number,
    };
    store.put_thumbnail(&a, "first", &[0, 255]).unwrap();
    store.put_thumbnail(&b, "first", b"b").unwrap();
    store.put(named_a, b"one", TTL).unwrap();
    store.put(named_b, b"two", TTL).unwrap();
    drop(store);

    let mut store = open(&paths, u64::MAX);
    assert_eq!(store.get(first).unwrap(), Some(vec![0, 255]));
    assert_eq!(store.get(changed).unwrap(), None);
    store.put_thumbnail(&a, "changed", b"new").unwrap();
    assert_eq!(store.get(first).unwrap(), None);
    assert_eq!(store.get(changed).unwrap(), Some(b"new".to_vec()));
    assert!(store.invalidate(first).unwrap());
    assert!(!store.invalidate(changed).unwrap());
    assert_eq!(store.get(other).unwrap(), Some(b"b".to_vec()));
    assert_eq!(store.get(named_a).unwrap(), Some(b"one".to_vec()));
    assert_eq!(store.get(named_b).unwrap(), Some(b"two".to_vec()));
}

#[test]
fn exact_fit_replacement_and_hits_determine_which_entries_survive() {
    let root = tempdir().unwrap();
    let mut store = open(&paths(&root), 6);
    for key in ["a", "b", "c"] {
        store.put(named(key), b"xx", TTL).unwrap();
    }
    // At exact capacity, promote a, then grow c. Only b should be evicted.
    assert_eq!(store.get(named("a")).unwrap(), Some(b"xx".to_vec()));
    store.put(named("c"), b"yyyy", TTL).unwrap();
    assert_eq!(store.get(named("b")).unwrap(), None);
    assert_eq!(store.get(named("a")).unwrap(), Some(b"xx".to_vec()));
    assert_eq!(store.get(named("c")).unwrap(), Some(b"yyyy".to_vec()));
    assert!(matches!(
        store.put(named("c"), b"1234567", TTL),
        Err(StorageError::CacheValueTooLarge { size: 7, limit: 6 })
    ));
    assert_eq!(store.get(named("c")).unwrap(), Some(b"yyyy".to_vec()));
    assert_eq!(store.get(named("a")).unwrap(), Some(b"xx".to_vec()));
    store.put(named("d"), b"123456", TTL).unwrap();
    assert_eq!(store.get(named("a")).unwrap(), None);
    assert_eq!(store.get(named("c")).unwrap(), None);
    assert_eq!(store.get(named("d")).unwrap(), Some(b"123456".to_vec()));
}

#[test]
fn prune_applies_smaller_limit_using_persisted_recency() {
    let root = tempdir().unwrap();
    let paths = paths(&root);
    let mut store = open(&paths, 9);
    for key in ["a", "b", "c"] {
        store.put(named(key), b"123", TTL).unwrap();
    }
    assert!(store.get(named("a")).unwrap().is_some());
    drop(store);
    let mut store = open(&paths, 4);
    assert_eq!(store.prune().unwrap(), 2);
    assert_eq!(store.get(named("a")).unwrap(), Some(b"123".to_vec()));
    assert_eq!(store.get(named("b")).unwrap(), None);
    assert_eq!(store.get(named("c")).unwrap(), None);
    assert_eq!(store.prune().unwrap(), 0);
}

#[test]
fn zero_ttl_invalidates_only_the_target_and_zero_budget_accepts_empty_values() {
    let root = tempdir().unwrap();
    let paths = paths(&root);
    let mut store = open(&paths, 3);
    store.put(named("a"), b"a", TTL).unwrap();
    store.put(named("b"), b"bb", TTL).unwrap();
    store.put(named("a"), b"123", Duration::ZERO).unwrap();
    assert_eq!(store.get(named("a")).unwrap(), None);
    assert_eq!(store.get(named("b")).unwrap(), Some(b"bb".to_vec()));
    assert!(matches!(
        store.put(named("b"), b"x", Duration::MAX),
        Err(StorageError::CacheTimestampOutOfRange)
    ));
    assert_eq!(store.get(named("b")).unwrap(), Some(b"bb".to_vec()));
    drop(store);
    let mut store = open(&paths, 0);
    store.put(named("empty"), b"", TTL).unwrap();
    assert_eq!(store.get(named("empty")).unwrap(), Some(Vec::new()));
    assert_eq!(store.get(named("b")).unwrap(), None);
}

#[test]
fn failed_insert_rolls_back_replacement_and_eviction_then_allows_retry() {
    let root = tempdir().unwrap();
    let paths = paths(&root);
    let mut store = open(&paths, 4);
    store.put(named("target"), b"aa", TTL).unwrap();
    store.put(named("neighbor"), b"bb", TTL).unwrap();
    let admin = Connection::open(paths.cache_file()).unwrap();
    admin
        .execute_batch(
            "CREATE TRIGGER reject_insert BEFORE INSERT ON cache_entries
         BEGIN SELECT RAISE(ABORT, 'injected failure'); END",
        )
        .unwrap();
    assert!(matches!(
        store.put(named("target"), b"1234", TTL),
        Err(StorageError::Sqlite(_))
    ));
    assert_eq!(store.get(named("target")).unwrap(), Some(b"aa".to_vec()));
    assert_eq!(store.get(named("neighbor")).unwrap(), Some(b"bb".to_vec()));
    admin.execute_batch("DROP TRIGGER reject_insert").unwrap();
    store.put(named("target"), b"1234", TTL).unwrap();
    assert_eq!(store.get(named("target")).unwrap(), Some(b"1234".to_vec()));
    assert_eq!(store.get(named("neighbor")).unwrap(), None);
}

#[test]
fn concurrent_connections_share_one_payload_budget() {
    let root = tempdir().unwrap();
    let paths = paths(&root);
    let ready = Barrier::new(2);
    let first = open(&paths, 4);
    let second = open(&paths, 4);
    let write = |mut store: CacheStore, key: &str, value: &[u8]| {
        ready.wait();
        store.put(named(key), value, TTL).unwrap();
    };
    thread::scope(|scope| {
        let a = scope.spawn(|| write(first, "a", b"abcd"));
        write(second, "b", b"1234");
        a.join().unwrap();
    });
    let mut store = open(&paths, 4);
    let a = store.get(named("a")).unwrap();
    let b = store.get(named("b")).unwrap();
    assert!(matches!(
        (a.as_deref(), b.as_deref()),
        (Some(b"abcd"), None) | (None, Some(b"1234"))
    ));
    assert_eq!(store.prune().unwrap(), 0);
}

#[test]
fn clearing_the_cache_preserves_downloads_and_metadata() {
    let root = tempdir().unwrap();
    let paths = paths(&root);
    let post = Post::new(post("example"), vec![], Rating::General, None, None);
    let mut metadata = MetadataStore::open(&paths).unwrap();
    metadata.save_post(&post).unwrap();
    let saved = FileStore::new(&paths)
        .save(&post.id, None, b"original".as_slice())
        .unwrap();
    let mut store = open(&paths, 32);
    store.put(named("key"), b"value", TTL).unwrap();
    store
        .put_thumbnail(&post.id, "preview", b"thumbnail")
        .unwrap();
    assert_eq!(store.clear().unwrap(), 2);
    assert_eq!(store.clear().unwrap(), 0);
    drop(store);
    assert_eq!(open(&paths, 32).clear().unwrap(), 0);
    assert_eq!(metadata.get_post(&post.id).unwrap(), Some(post));
    assert_eq!(fs::read(saved.path).unwrap(), b"original");
}
