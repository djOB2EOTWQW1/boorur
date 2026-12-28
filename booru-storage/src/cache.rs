use crate::{AppPaths, StorageError, db::migrate};
use booru_core::{PostId, ThumbnailRequest};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use std::borrow::Cow;
use std::fs;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MIGRATIONS: &[&str] = &[include_str!("../cache_migrations/001_initial.sql")];

#[derive(Debug, Clone, Copy)]
pub struct CachePolicy {
    /// Limit on the sum of payload sizes across all namespaces.
    pub max_bytes: u64,
    pub thumbnail_ttl: Duration,
}

impl Default for CachePolicy {
    fn default() -> Self {
        Self {
            max_bytes: 256 * 1024 * 1024,
            thumbnail_ttl: Duration::from_secs(7 * 24 * 60 * 60),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum CacheKey<'a> {
    /// The post identifies the entry. The URL validates the stored preview on lookup.
    Thumbnail {
        post: &'a PostId,
        preview_url: &'a str,
    },
    Named {
        namespace: &'a str,
        key: &'a str,
    },
}

impl<'a> CacheKey<'a> {
    fn identity(self) -> (&'static str, &'a str, Cow<'a, str>) {
        match self {
            Self::Thumbnail { post, .. } => (
                "thumbnail",
                post.site.as_str(),
                Cow::Owned(post.number.to_string()),
            ),
            Self::Named { namespace, key } => ("named", namespace, Cow::Borrowed(key)),
        }
    }

    fn preview_url(self) -> Option<&'a str> {
        match self {
            Self::Thumbnail { preview_url, .. } => Some(preview_url),
            Self::Named { .. } => None,
        }
    }
}

#[derive(Debug)]
pub struct CacheStore {
    connection: Connection,
    _lease: Option<std::sync::Arc<std::fs::File>>,
    policy: CachePolicy,
    now: fn() -> SystemTime,
}

impl CacheStore {
    /// Create or reopen the cache. Use prune to apply a smaller budget immediately.
    pub fn open(paths: &AppPaths, policy: CachePolicy) -> Result<Self, StorageError> {
        fs::create_dir_all(paths.cache_dir()).map_err(|source| StorageError::CacheDirectory {
            path: paths.cache_dir().to_owned(),
            source,
        })?;
        let mut connection = Connection::open(paths.cache_file())?;
        migrate(&mut connection, MIGRATIONS)?;
        Ok(Self {
            connection,
            _lease: paths.lease.clone(),
            policy,
            now: SystemTime::now,
        })
    }

    /// Read and promote a fresh matching entry without extending its TTL.
    pub fn get(&mut self, key: CacheKey<'_>) -> Result<Option<Vec<u8>>, StorageError> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (kind, namespace, name) = key.identity();
        let value = tx
            .query_row(
                "UPDATE cache_entries
                 SET last_used = (SELECT coalesce(max(last_used), 0) + 1 FROM cache_entries)
                 WHERE kind = ?1 AND namespace = ?2 AND entry_key = ?3
                     AND preview_url IS ?4 AND expires_at_ns > ?5
                 RETURNING value",
                params![
                    kind,
                    namespace,
                    name,
                    key.preview_url(),
                    timestamp((self.now)())?
                ],
                |row| row.get(0),
            )
            .optional()?;
        tx.commit()?;
        Ok(value)
    }

    /// Store a preview using the thumbnail TTL configured for this store.
    pub fn put_thumbnail(
        &mut self,
        post: &PostId,
        preview_url: &str,
        value: &[u8],
    ) -> Result<(), StorageError> {
        self.put(
            CacheKey::Thumbnail { post, preview_url },
            value,
            self.policy.thumbnail_ttl,
        )
    }

    pub(crate) fn put_current_thumbnail(
        &mut self,
        request: &ThumbnailRequest,
        value: &[u8],
    ) -> Result<(), StorageError> {
        self.put_if(
            CacheKey::Thumbnail {
                post: request.post(),
                preview_url: request.preview_url(),
            },
            value,
            self.policy.thumbnail_ttl,
            || request.is_current(),
        )
    }

    /// Replace the value and evict entries atomically. A zero TTL expires immediately.
    pub fn put(
        &mut self,
        key: CacheKey<'_>,
        value: &[u8],
        ttl: Duration,
    ) -> Result<(), StorageError> {
        self.put_if(key, value, ttl, || true)
    }

    fn put_if(
        &mut self,
        key: CacheKey<'_>,
        value: &[u8],
        ttl: Duration,
        current: impl FnOnce() -> bool,
    ) -> Result<(), StorageError> {
        let size = value.len() as u64;
        let limit = self.policy.max_bytes;
        if size > limit {
            return Err(StorageError::CacheValueTooLarge { size, limit });
        }
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Check after obtaining the SQLite writer lock, also across independent connections.
        if !current() {
            return Ok(());
        }
        let now = (self.now)();
        let expiration = now
            .checked_add(ttl)
            .ok_or(StorageError::CacheTimestampOutOfRange)?;
        let expires_at = timestamp(expiration)?;
        delete_key(&tx, key)?;
        delete_expired(&tx, timestamp(now)?)?;
        if ttl.is_zero() {
            trim_to(&tx, limit)?;
        } else {
            trim_to(&tx, limit - size)?;
            let (kind, namespace, name) = key.identity();
            tx.execute(
                "INSERT INTO cache_entries
                     (kind, namespace, entry_key, preview_url, expires_at_ns, last_used, value)
                 SELECT ?1, ?2, ?3, ?4, ?5, coalesce(max(last_used), 0) + 1, ?6
                 FROM cache_entries",
                params![kind, namespace, name, key.preview_url(), expires_at, value],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Remove one identity. For thumbnails this removes the post's current preview, at any URL.
    pub fn invalidate(&mut self, key: CacheKey<'_>) -> Result<bool, StorageError> {
        Ok(delete_key(&self.connection, key)? != 0)
    }

    /// Remove expired entries and enforce this store's payload budget. Return the number removed.
    pub fn prune(&mut self) -> Result<usize, StorageError> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let expired = delete_expired(&tx, timestamp((self.now)())?)?;
        let evicted = trim_to(&tx, self.policy.max_bytes)?;
        tx.commit()?;
        Ok(expired + evicted)
    }

    /// Remove thumbnails while retaining all named cache namespaces.
    pub fn clear_thumbnails(&mut self) -> Result<usize, StorageError> {
        Ok(self
            .connection
            .execute("DELETE FROM cache_entries WHERE kind = 'thumbnail'", [])?)
    }

    pub fn clear_all_named(&mut self) -> Result<usize, StorageError> {
        Ok(self
            .connection
            .execute("DELETE FROM cache_entries WHERE kind = 'named'", [])?)
    }
    /// Remove entries in a single named cache namespace.
    pub fn clear_named(&mut self, namespace: &str) -> Result<usize, StorageError> {
        Ok(self.connection.execute(
            "DELETE FROM cache_entries WHERE kind = 'named' AND namespace = ?1",
            [namespace],
        )?)
    }

    /// Remove expired entries without changing the configured payload limit.
    pub fn expire(&mut self) -> Result<usize, StorageError> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let expired = delete_expired(&tx, timestamp((self.now)())?)?;
        tx.commit()?;
        Ok(expired)
    }

    /// Enforce a new payload limit immediately, independently of expiration.
    pub fn set_limit(&mut self, max_bytes: u64) -> Result<usize, StorageError> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let removed = trim_to(&tx, max_bytes)?;
        tx.commit()?;
        self.policy.max_bytes = max_bytes;
        Ok(removed)
    }

    /// Adopt an already committed policy even when immediate cleanup fails.
    /// All later writes enforce the persisted limit and lifetime.
    pub fn apply_persisted_policy(&mut self, policy: CachePolicy) -> Result<usize, StorageError> {
        self.policy = policy;
        self.prune()
    }

    /// Apply a TTL to future thumbnail writes. Existing deadlines are retained.
    pub fn set_thumbnail_ttl(&mut self, ttl: Duration) {
        self.policy.thumbnail_ttl = ttl;
    }

    /// Reclaim unused SQLite pages on disk. Keep this explicit because VACUUM
    /// requires temporary space and can be busy while another connection writes.
    pub fn compact(&mut self) -> Result<(), StorageError> {
        self.connection.execute_batch("VACUUM")?;
        Ok(())
    }

    /// Remove all entries from the cache database and return the number removed.
    pub fn clear(&mut self) -> Result<usize, StorageError> {
        Ok(self.connection.execute("DELETE FROM cache_entries", [])?)
    }
}

fn timestamp(time: SystemTime) -> Result<i64, StorageError> {
    let since_epoch = time
        .duration_since(UNIX_EPOCH)
        .map_err(|_| StorageError::CacheTimestampOutOfRange)?;
    i64::try_from(since_epoch.as_nanos()).map_err(|_| StorageError::CacheTimestampOutOfRange)
}

fn delete_key(connection: &Connection, key: CacheKey<'_>) -> rusqlite::Result<usize> {
    connection.execute(
        "DELETE FROM cache_entries WHERE kind = ?1 AND namespace = ?2 AND entry_key = ?3",
        key.identity(),
    )
}

fn delete_expired(tx: &Transaction<'_>, now: i64) -> rusqlite::Result<usize> {
    tx.execute("DELETE FROM cache_entries WHERE expires_at_ns <= ?1", [now])
}

fn trim_to(tx: &Transaction<'_>, limit: u64) -> rusqlite::Result<usize> {
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let total: i64 = tx.query_row(
        "SELECT coalesce(sum(value_bytes), 0) FROM cache_entries",
        [],
        |row| row.get(0),
    )?;
    if total <= limit {
        return Ok(0);
    }
    // Walk the LRU index up to the oldest prefix that frees enough payload bytes.
    tx.execute(
        "DELETE FROM cache_entries WHERE last_used <= (
             SELECT last_used FROM (
                 SELECT last_used, sum(value_bytes) OVER (ORDER BY last_used) AS freed
                 FROM cache_entries
             ) WHERE freed >= ?1 ORDER BY last_used LIMIT 1
         )",
        [total - limit],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use booru_core::SiteId;

    #[test]
    fn thumbnail_expires_at_its_original_deadline_across_hits_and_reopen() {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(root.path(), root.path(), root.path());
        let policy = CachePolicy::default();
        assert_eq!(policy.max_bytes, 256 * 1024 * 1024);
        assert_eq!(policy.thumbnail_ttl, Duration::from_secs(604800));
        let post = PostId {
            site: SiteId::new("example").unwrap(),
            number: 7,
        };
        let key = CacheKey::Thumbnail {
            post: &post,
            preview_url: "preview",
        };
        let mut store = CacheStore::open(&paths, policy).unwrap();
        store.now = || UNIX_EPOCH;
        store.put_thumbnail(&post, "preview", b"x").unwrap();
        drop(store);

        let mut store = CacheStore::open(&paths, policy).unwrap();
        // Windows SystemTime has 100 ns precision.
        store.now = || UNIX_EPOCH + Duration::from_secs(604800) - Duration::from_nanos(100);
        assert_eq!(store.get(key).unwrap().as_deref(), Some(b"x".as_slice()));
        store.now = || UNIX_EPOCH + Duration::from_secs(604800);
        assert_eq!(store.get(key).unwrap(), None);
        assert_eq!(store.prune().unwrap(), 1);
        assert_eq!(store.prune().unwrap(), 0);
    }

    #[test]
    fn put_reclaims_expired_space_before_evicting_any_fresh_value() {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(root.path(), root.path(), root.path());
        let policy = CachePolicy {
            max_bytes: 2,
            ..CachePolicy::default()
        };
        let mut store = CacheStore::open(&paths, policy).unwrap();
        let key = |key| CacheKey::Named {
            namespace: "test",
            key,
        };
        store.now = || UNIX_EPOCH;
        store
            .put(key("older"), b"a", Duration::from_secs(2))
            .unwrap();
        store
            .put(key("expired"), b"b", Duration::from_secs(1))
            .unwrap();
        store.now = || UNIX_EPOCH + Duration::from_secs(1);
        store.put(key("new"), b"c", Duration::from_secs(2)).unwrap();
        assert!(!store.invalidate(key("expired")).unwrap());
        assert_eq!(store.get(key("older")).unwrap(), Some(vec![b'a']));
        assert_eq!(store.get(key("new")).unwrap(), Some(vec![b'c']));
    }
}

#[test]
fn persisted_policy_survives_failed_cleanup() {
    let root = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(root.path(), root.path(), root.path());
    let mut store = CacheStore::open(&paths, CachePolicy::default()).unwrap();
    let policy = CachePolicy {
        max_bytes: 123,
        thumbnail_ttl: Duration::from_secs(60),
    };
    store
        .connection
        .execute_batch("PRAGMA query_only=ON")
        .unwrap();
    assert!(store.apply_persisted_policy(policy).is_err());
    assert_eq!(store.policy.max_bytes, 123);
    assert_eq!(store.policy.thumbnail_ttl, policy.thumbnail_ttl);
}
