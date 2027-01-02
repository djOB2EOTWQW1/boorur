use crate::AppPaths;
use rusqlite::{Connection, TransactionBehavior};
use std::{fs, io, path::PathBuf};
use thiserror::Error;

const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/001_initial.sql"),
    include_str!("../migrations/002_post_metadata.sql"),
    include_str!("../migrations/003_bookmarks.sql"),
    include_str!("../migrations/004_bookmark_order.sql"),
    include_str!("../migrations/005_bookmark_auto_add.sql"),
    include_str!("../migrations/006_bookmark_auto_add_default.sql"),
    include_str!("../migrations/007_local_media.sql"),
];

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum StorageError {
    #[error("could not create cache directory {path}: {source}")]
    CacheDirectory { path: PathBuf, source: io::Error },
    #[error("cache value of {size} bytes exceeds the limit of {limit} bytes")]
    CacheValueTooLarge { size: u64, limit: u64 },
    #[error("cache timestamp is outside the supported Unix nanosecond range")]
    CacheTimestampOutOfRange,
    #[error("could not create data directory {path}: {source}")]
    DataDirectory { path: PathBuf, source: io::Error },
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("unsupported database schema version {0}")]
    UnsupportedVersion(i32),
    #[error("unversioned database already contains schema objects")]
    UnversionedSchema,
    #[error("invalid stored rating {0:?}")]
    InvalidRating(String),
    #[error("invalid stored post metadata")]
    InvalidMetadata,
    #[error("local media file identity is unavailable or conflicts with an existing entry")]
    InvalidLocalMedia,
    #[error("invalid stored tag: {0}")]
    InvalidTag(#[from] booru_core::TagError),
}

#[derive(Debug)]
pub struct MetadataStore {
    pub(crate) connection: Connection,
    _lease: Option<std::sync::Arc<std::fs::File>>,
}

impl MetadataStore {
    /// Open the metadata database, creating the data directory and migrating as needed.
    pub fn open(paths: &AppPaths) -> Result<Self, StorageError> {
        fs::create_dir_all(paths.data_dir()).map_err(|source| StorageError::DataDirectory {
            path: paths.data_dir().to_owned(),
            source,
        })?;
        let mut connection = Connection::open(paths.metadata_file())?;
        connection.pragma_update(None, "foreign_keys", true)?;
        migrate(&mut connection, MIGRATIONS)?;
        Ok(Self {
            connection,
            _lease: paths.lease.clone(),
        })
    }
}

pub(crate) fn migrate(
    connection: &mut Connection,
    migrations: &[&str],
) -> Result<(), StorageError> {
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i32 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version == 3 && migrations.len() >= 4 {
        preserve_v3(&tx)?;
    }
    let applied =
        usize::try_from(version).map_err(|_| StorageError::UnsupportedVersion(version))?;
    let pending = migrations
        .get(applied..)
        .ok_or(StorageError::UnsupportedVersion(version))?;
    if applied == 0 {
        let nonempty: bool =
            tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema)", [], |row| {
                row.get(0)
            })?;
        if nonempty {
            return Err(StorageError::UnversionedSchema);
        }
    }
    for (next_version, sql) in (version + 1..).zip(pending) {
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", next_version)?;
    }
    tx.commit()?;
    Ok(())
}

impl StorageError {
    pub(crate) fn issue(&self) -> booru_core::StoreIssue {
        use booru_core::StoreIssue;
        use rusqlite::ErrorCode;
        match self {
            Self::Sqlite(error) => match error.sqlite_error_code() {
                Some(ErrorCode::DiskFull) => StoreIssue::NoSpace,
                Some(ErrorCode::PermissionDenied | ErrorCode::ReadOnly) => {
                    StoreIssue::PermissionDenied
                }
                _ => StoreIssue::Sqlite,
            },
            Self::CacheDirectory { source, .. } | Self::DataDirectory { source, .. } => {
                StoreIssue::from_io(source.kind())
            }
            _ => StoreIssue::Other,
        }
    }
}

// The immediate migration transaction excludes writers. Use a second, read-only
// connection for the SQLite backup so WAL pages are included as well.
fn preserve_v3(tx: &Connection) -> Result<(), StorageError> {
    let path = PathBuf::from(tx.path().ok_or(StorageError::UnversionedSchema)?);
    let dir = path.parent().ok_or(StorageError::UnversionedSchema)?;
    let io = |source| StorageError::DataDirectory {
        path: dir.into(),
        source,
    };
    let tmp = tempfile::Builder::new()
        .prefix("metadata-v3-")
        .suffix(".sqlite3")
        .tempfile_in(dir)
        .map_err(io)?;
    let src = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    src.backup("main", tmp.path(), Some(|_| {}))?;
    let check = Connection::open(tmp.path())?;
    if check.query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0))? != "ok"
        || check.pragma_query_value(None, "user_version", |row| row.get::<_, i32>(0))? != 3
    {
        return Err(io(io::Error::other("invalid v3 snapshot")));
    }
    drop(check);
    let dest = dir.join("metadata-v3.sqlite3");
    if dest.exists() {
        tmp.keep().map_err(|e| io(e.error))?;
    } else {
        tmp.persist_noclobber(dest).map_err(|e| io(e.error))?;
    }
    Ok(())
}
