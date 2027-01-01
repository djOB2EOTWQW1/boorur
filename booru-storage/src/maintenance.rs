use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

use rusqlite::{Connection, OpenFlags};
use thiserror::Error;

use crate::{
    AppPaths, CachePolicy, CacheStore, History, HistoryPolicy, MetadataStore,
    profile::{self, Locations},
};

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum MaintenanceError {
    #[error("close all clients using this profile before continuing")]
    Busy,
    #[error("destination overlaps profile data: {0}")]
    Overlap(PathBuf),
    #[error("expected a regular file or directory at {0}")]
    InvalidEntry(PathBuf),
    #[error("location overrides are invalid or unsupported")]
    InvalidLocations,
    #[error("this data class cannot be relocated")]
    UnsupportedClass,
    #[error("backup is incomplete, damaged or uses an unsupported format")]
    InvalidBackup,
    #[error("SQLite integrity check failed for {0}")]
    Integrity(PathBuf),
    #[error("data changed while copying {0}")]
    Changed(PathBuf),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Storage(#[from] crate::StorageError),
    #[error(transparent)]
    Config(#[from] crate::ConfigError),
    #[error(transparent)]
    Preferences(#[from] crate::PreferenceError),
    #[error(transparent)]
    Rules(#[from] crate::RulesError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataClass {
    Metadata,
    Bookmarks,
    Downloads,
    Settings,
    History,
    TabState,
    CacheDatabase,
    Thumbnails,
    NamedCache,
    Logs,
}

#[derive(Debug, PartialEq, Eq)]
pub struct DataUsage {
    pub class: DataClass,
    /// Location shared with the owning class for logical subsets.
    pub path: Option<PathBuf>,
    /// File lengths, including SQLite sidecars. Shared files are counted once.
    pub file_bytes: Option<u64>,
    /// Value bytes for logical subsets.
    pub payload_bytes: Option<u64>,
}

/// Exclusive access to the profile. Hold it until copying and activation finish.
/// The caller can reopen the application as soon as this value is dropped.
pub struct Maintenance {
    _lease: File,
    defaults: AppPaths,
    locations: Locations,
}

impl Maintenance {
    pub fn open(defaults: &AppPaths) -> Result<Self, MaintenanceError> {
        let lease = profile::lock(defaults, true)?;
        Ok(Self {
            _lease: lease,
            defaults: defaults.clone(),
            locations: Locations::load(defaults)?,
        })
    }

    pub(crate) fn paths(&self) -> AppPaths {
        self.locations.paths(self.defaults.config_dir())
    }

    pub fn inventory(&self) -> Result<Vec<DataUsage>, MaintenanceError> {
        inventory(&self.paths())
    }
    /// Relocate persistent data, the cache database or managed downloads into a
    /// new directory. Keep the previous location available for manual recovery.
    pub fn relocate(
        &mut self,
        class: DataClass,
        destination: &Path,
    ) -> Result<(), MaintenanceError> {
        let paths = self.paths();
        let destination = self.destination(destination)?;
        let stage = Stage::new(&destination)?;
        let mut next = self.locations.clone();
        let root = stage.contents();
        let staged = AppPaths::new(paths.config_dir(), &root, &root);
        match class {
            DataClass::Metadata => {
                snapshot(&paths.metadata_file(), &staged.metadata_file())?;
                snapshot(&paths.history_file(), &staged.history_file())?;
                if entry(&staged.metadata_file())?.is_some() {
                    MetadataStore::open(&staged)?;
                }
                if entry(&staged.history_file())?.is_some() {
                    History::open(&staged, HistoryPolicy::Forever, 0)?;
                }
                copy_optional(&paths.session_file(), &staged.session_file())?;
                next.data = destination.clone();
            }
            DataClass::CacheDatabase => {
                snapshot(&paths.cache_file(), &staged.cache_file())?;
                if entry(&staged.cache_file())?.is_some() {
                    CacheStore::open(&staged, CachePolicy::default())?;
                }
                next.cache = destination.clone();
            }
            DataClass::Downloads => {
                copy_tree(&paths.downloads_dir(), &root)?;
                next.downloads = destination.clone();
            }
            _ => return Err(MaintenanceError::UnsupportedClass),
        }
        stage.publish(&destination)?;
        // A failed activation leaves the old pointer and a complete inactive copy.
        if matches!(class, DataClass::Downloads) && entry(&paths.metadata_file())?.is_some() {
            let mut db = Connection::open_with_flags(
                paths.metadata_file(),
                OpenFlags::SQLITE_OPEN_READ_WRITE,
            )?;
            let tx = db.transaction()?;
            crate::backup::copy_bindings(&tx, &paths, &destination.canonicalize()?, false)?;
            next.save(&paths)?;
            if let Err(error) = tx.commit() {
                self.locations.save(&paths)?;
                return Err(error.into());
            }
        } else {
            next.save(&paths)?;
        }
        self.locations = next;
        Ok(())
    }

    pub(crate) fn destination(&self, destination: &Path) -> Result<PathBuf, MaintenanceError> {
        let paths = self.paths();
        let roots = [paths.config_dir(), paths.data_dir(), paths.cache_dir()];
        let downloads = paths.downloads_dir();
        new_destination(destination, roots.into_iter().chain([downloads.as_path()]))
    }
}

pub(crate) fn settings_files(paths: &AppPaths) -> [PathBuf; 4] {
    [
        paths.config_file(),
        paths.gui_file(),
        paths.rules_file(),
        paths.window_state_file(),
    ]
}

fn usage(
    class: DataClass,
    path: &Path,
    file_bytes: Option<u64>,
    payload_bytes: Option<u64>,
) -> DataUsage {
    DataUsage {
        class,
        path: Some(path.into()),
        file_bytes,
        payload_bytes,
    }
}

fn add(left: u64, right: u64) -> io::Result<u64> {
    left.checked_add(right)
        .ok_or_else(|| io::Error::other("size overflow"))
}

fn sum_column(db: &Connection, sql: &str) -> Result<u64, MaintenanceError> {
    let count: i64 = db.query_row(sql, [], |row| row.get(0))?;
    u64::try_from(count).map_err(|error| io::Error::other(error).into())
}

pub(crate) fn entry(path: &Path) -> Result<Option<fs::Metadata>, MaintenanceError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() || meta.is_dir() => Ok(Some(meta)),
        Ok(_) => Err(MaintenanceError::InvalidEntry(path.into())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn file_bytes(path: &Path) -> Result<u64, MaintenanceError> {
    match entry(path)? {
        Some(meta) if meta.is_file() => Ok(meta.len()),
        Some(_) => Err(MaintenanceError::InvalidEntry(path.into())),
        None => Ok(0),
    }
}

fn database_bytes(path: &Path) -> Result<u64, MaintenanceError> {
    let mut total = file_bytes(path)?;
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut sidecar = path.as_os_str().to_os_string();
        sidecar.push(suffix);
        total = add(total, file_bytes(Path::new(&sidecar))?)?;
    }
    Ok(total)
}

fn tree_bytes(root: &Path) -> Result<u64, MaintenanceError> {
    let mut total = 0;
    for file in tree_files(root)? {
        total = add(total, file_bytes(&root.join(file))?)?;
    }
    Ok(total)
}

pub(crate) fn tree_files(root: &Path) -> Result<Vec<PathBuf>, MaintenanceError> {
    let mut files = Vec::new();
    if let Some(meta) = entry(root)? {
        if !meta.is_dir() {
            return Err(MaintenanceError::InvalidEntry(root.into()));
        }
        let mut pending = vec![PathBuf::new()];
        while let Some(directory) = pending.pop() {
            for child in fs::read_dir(root.join(&directory))? {
                let child = child?;
                let name = child.file_name();
                let relative = directory.join(&name);
                let kind = child.file_type()?;
                if kind.is_dir() && !name.to_string_lossy().starts_with(".partial-") {
                    pending.push(relative);
                } else if kind.is_file() {
                    files.push(relative);
                } else if !kind.is_dir() {
                    return Err(MaintenanceError::InvalidEntry(child.path()));
                }
            }
        }
        files.sort();
    }
    Ok(files)
}

pub(crate) fn copy_tree(source: &Path, target: &Path) -> Result<(), MaintenanceError> {
    for relative in tree_files(source)? {
        let target = target.join(&relative);
        fs::create_dir_all(target.parent().unwrap())?;
        copy_file(&source.join(relative), &target)?;
    }
    Ok(())
}

pub(crate) fn copy_optional(source: &Path, target: &Path) -> Result<(), MaintenanceError> {
    if entry(source)?.is_some() {
        copy_file(source, target)?;
    }
    Ok(())
}

pub(crate) fn copy_file(source: &Path, target: &Path) -> Result<(), MaintenanceError> {
    use std::io::{BufRead, BufReader};
    let size = file_bytes(source)?;
    #[cfg(windows)]
    let copied = {
        let mut input = File::open(source)?;
        let mut output = File::create(target)?;
        let length = io::copy(&mut input, &mut output)?;
        output.sync_all()?;
        fs::set_permissions(target, input.metadata()?.permissions())?;
        length
    };
    #[cfg(not(windows))]
    let copied = fs::copy(source, target)?;
    if copied != size {
        return Err(MaintenanceError::Changed(source.into()));
    }
    let mut left = BufReader::new(File::open(source)?);
    let mut right = BufReader::new(File::open(target)?);
    loop {
        let l = left.fill_buf()?;
        let r = right.fill_buf()?;
        let length = l.len().min(r.len());
        if l[..length] != r[..length] || (length == 0 && l.len() != r.len()) {
            return Err(MaintenanceError::Changed(source.into()));
        }
        if length == 0 {
            break;
        }
        left.consume(length);
        right.consume(length);
    }
    #[cfg(not(windows))]
    File::open(target)?.sync_all()?;
    Ok(())
}

pub(crate) fn read_database(path: &Path) -> Result<Option<Connection>, MaintenanceError> {
    match entry(path)? {
        Some(meta) if meta.is_file() => Ok(Some(Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?)),
        Some(_) => Err(MaintenanceError::InvalidEntry(path.into())),
        None => Ok(None),
    }
}

pub(crate) fn validate_database(db: &Connection, path: &Path) -> Result<(), MaintenanceError> {
    let check: String = db.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    if check != "ok" || db.prepare("PRAGMA foreign_key_check")?.exists([])? {
        return Err(MaintenanceError::Integrity(path.into()));
    }
    Ok(())
}

pub(crate) fn snapshot(source: &Path, destination: &Path) -> Result<(), MaintenanceError> {
    use rusqlite::backup::{Backup, StepResult};
    let Some(source) = read_database(source)? else {
        return Ok(());
    };
    let mut output = Connection::open(destination)?;
    // No endless BUSY loop. The exclusive profile lease covers app writers.
    match Backup::new(&source, &mut output)?.step(-1)? {
        StepResult::Done => (),
        _ => return Err(MaintenanceError::Busy),
    }
    output.pragma_update(None, "journal_mode", "DELETE")?;
    validate_database(&output, destination)?;
    Ok(())
}

fn resolve_existing_prefix(path: &Path) -> io::Result<PathBuf> {
    let path = profile::absolute(path)?;
    match fs::canonicalize(&path) {
        Ok(resolved) => Ok(resolved),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let parent = path.parent().ok_or(error)?;
            let name = path
                .file_name()
                .ok_or_else(|| io::Error::other("invalid path"))?;
            Ok(resolve_existing_prefix(parent)?.join(name))
        }
        Err(error) => Err(error),
    }
}

pub(crate) fn new_destination<'a>(
    path: &Path,
    protected: impl IntoIterator<Item = &'a Path>,
) -> Result<PathBuf, MaintenanceError> {
    let name = path
        .file_name()
        .ok_or_else(|| MaintenanceError::InvalidEntry(path.into()))?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let destination = fs::canonicalize(parent)?.join(name);
    for root in protected {
        let root = resolve_existing_prefix(root)?;
        if destination.starts_with(&root) || root.starts_with(&destination) {
            return Err(MaintenanceError::Overlap(destination));
        }
    }
    match fs::symlink_metadata(&destination) {
        Ok(_) => Err(io::Error::from(io::ErrorKind::AlreadyExists).into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(destination),
        Err(error) => Err(error.into()),
    }
}

pub(crate) struct Stage {
    directory: tempfile::TempDir,
}

impl Stage {
    pub fn new(destination: &Path) -> io::Result<Self> {
        let mut builder = tempfile::Builder::new();
        builder.prefix(".boorur-stage-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        let directory = builder.tempdir_in(destination.parent().unwrap())?;
        fs::create_dir(directory.path().join("contents"))?;
        Ok(Self { directory })
    }

    pub fn contents(&self) -> PathBuf {
        self.directory.path().join("contents")
    }

    #[cfg(windows)]
    pub fn publish(self, destination: &Path) -> io::Result<()> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::MoveFileW;

        let wide_path = |path: &Path| {
            let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
            if wide.contains(&0) {
                return Err(io::Error::from(io::ErrorKind::InvalidInput));
            }
            wide.push(0);
            Ok(wide)
        };
        let source = wide_path(&self.contents())?;
        let destination = wide_path(destination)?;
        // Both absolute paths are NUL-terminated. MoveFileW rejects an existing destination.
        // SAFETY: the two buffers remain valid for the duration of the call.
        if unsafe { MoveFileW(source.as_ptr(), destination.as_ptr()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    #[cfg(not(windows))]
    pub fn publish(self, destination: &Path) -> io::Result<()> {
        // Reserve the name before moving the validated tree into place.
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
            builder.mode(0o700);
            fs::set_permissions(self.contents(), fs::Permissions::from_mode(0o700))?;
        }
        builder.create(destination)?;
        if let Err(error) = fs::rename(self.contents(), destination) {
            let _ = fs::remove_dir(destination);
            return Err(error);
        }
        Ok(())
    }
}

/// Point-in-time estimates for a running client. Never use as a copy manifest.
pub fn inventory(paths: &AppPaths) -> Result<Vec<DataUsage>, MaintenanceError> {
    let metadata = paths.metadata_file();
    let cache = paths.cache_file();
    let mut settings_bytes = 0;
    for path in settings_files(paths) {
        settings_bytes = add(settings_bytes, file_bytes(&path)?)?;
    }
    let bookmarks = if let Some(db) = read_database(&metadata)? {
        if db.pragma_query_value(None, "user_version", |row| row.get::<_, i32>(0))? >= 3 {
            sum_column(
                &db,
                "SELECT coalesce(sum(length(bytes)), 0) FROM bookmark_media",
            )?
        } else {
            0
        }
    } else {
        0
    };
    let (thumbnails, named) = if let Some(db) = read_database(&cache)? {
        (
            sum_column(
                &db,
                "SELECT coalesce(sum(value_bytes), 0) FROM cache_entries WHERE kind = 'thumbnail'",
            )?,
            sum_column(
                &db,
                "SELECT coalesce(sum(value_bytes), 0) FROM cache_entries WHERE kind = 'named'",
            )?,
        )
    } else {
        (0, 0)
    };
    Ok(vec![
        usage(
            DataClass::Metadata,
            &metadata,
            Some(database_bytes(&metadata)?),
            None,
        ),
        usage(DataClass::Bookmarks, &metadata, None, Some(bookmarks)),
        usage(
            DataClass::Downloads,
            &paths.downloads_dir(),
            Some(tree_bytes(&paths.downloads_dir())?),
            None,
        ),
        usage(
            DataClass::Settings,
            paths.config_dir(),
            Some(settings_bytes),
            None,
        ),
        usage(
            DataClass::History,
            &paths.history_file(),
            Some(database_bytes(&paths.history_file())?),
            None,
        ),
        usage(
            DataClass::TabState,
            &paths.session_file(),
            Some(file_bytes(&paths.session_file())?),
            None,
        ),
        usage(
            DataClass::CacheDatabase,
            &cache,
            Some(database_bytes(&cache)?),
            None,
        ),
        usage(DataClass::Thumbnails, &cache, None, Some(thumbnails)),
        usage(DataClass::NamedCache, &cache, None, Some(named)),
        DataUsage {
            class: DataClass::Logs,
            path: None,
            file_bytes: None,
            payload_bytes: None,
        },
    ])
}
