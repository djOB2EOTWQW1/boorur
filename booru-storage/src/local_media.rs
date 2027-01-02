use crate::{
    MetadataStore, StorageError,
    posts::{parse_rating, read_post, write_post},
};
use booru_core::{Post, PostId, PublishedFileIdentity, RatingSelection, SavedFile, SiteId};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub struct LocalMediaEntry {
    pub id: i64,
    pub post: Post,
    pub file: LocalMediaFile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalMediaFile {
    pub path: PathBuf,
    pub size: u64,
    pub(crate) identity: Vec<u8>,
}

impl LocalMediaFile {
    /// Opaque version for matching a displayed row after a relink or restore.
    pub fn binding_version(&self) -> String {
        use sha2::{Digest, Sha256};
        let version = Sha256::new()
            .chain_update(&self.identity)
            .chain_update(self.size.to_be_bytes())
            .chain_update(encode_path(&self.path))
            .finalize();
        use base64::Engine;
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(version)
    }

    pub fn from_saved(saved: &SavedFile) -> Option<Self> {
        let path = std::path::absolute(&saved.path).ok()?;
        let name = path.file_name()?;
        let parent = path.parent()?;
        let path = fs::canonicalize(parent)
            .unwrap_or_else(|_| parent.to_owned())
            .join(name);
        Some(Self {
            path,
            size: saved.bytes_written,
            identity: identity(saved.published_identity.as_deref()?)?,
        })
    }

    /// Check the snapshot against an open file, including its type and size.
    pub fn matches(&self, file: &fs::File) -> io::Result<bool> {
        let metadata = file.metadata()?;
        #[cfg(windows)]
        let snapshot = crate::windows_file_identity(file)?;
        #[cfg(not(windows))]
        let snapshot = &metadata;
        #[cfg(windows)]
        let snapshot = &snapshot;
        Ok(metadata.is_file()
            && metadata.len() == self.size
            && identity(snapshot).as_ref() == Some(&self.identity))
    }

    pub fn open_matching(&self) -> io::Result<fs::File> {
        let file = open_regular(&self.path)?;
        if !self.matches(&file)? {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(file)
    }

    /// Capture a newly chosen file. Callers verify format before using it.
    pub fn capture(path: PathBuf, file: &fs::File) -> io::Result<Self> {
        let metadata = file.metadata()?;
        #[cfg(windows)]
        let snapshot = crate::windows_file_identity(file)?;
        #[cfg(not(windows))]
        let snapshot = &metadata;
        #[cfg(windows)]
        let snapshot = &snapshot;
        let identity = identity(snapshot).ok_or(io::ErrorKind::Unsupported)?;
        if !path.is_absolute() || !metadata.is_file() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(Self {
            path,
            size: metadata.len(),
            identity,
        })
    }
}

/// Reject links, reparse points and special files anywhere in a chosen path.
pub fn open_regular(path: &Path) -> io::Result<fs::File> {
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    for (depth, part) in path.ancestors().enumerate() {
        let metadata = fs::symlink_metadata(part)?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
            if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        if (depth == 0 && !metadata.is_file()) || (depth > 0 && !metadata.is_dir()) {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    fs::File::open(path)
}

#[cfg(target_os = "linux")]
fn identity(metadata: &PublishedFileIdentity) -> Option<Vec<u8>> {
    use std::os::unix::fs::MetadataExt;
    let mut value = vec![1];
    value.extend(metadata.dev().to_be_bytes());
    value.extend(metadata.ino().to_be_bytes());
    value.extend(metadata.ctime().to_be_bytes());
    value.extend(metadata.ctime_nsec().to_be_bytes());
    Some(value)
}

#[cfg(windows)]
fn identity(snapshot: &PublishedFileIdentity) -> Option<Vec<u8>> {
    let mut value = vec![2];
    value.extend(snapshot.volume_serial.to_be_bytes());
    value.extend(snapshot.file_id);
    value.extend(snapshot.last_write_time.to_be_bytes());
    value.extend(snapshot.change_time.to_be_bytes());
    Some(value)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn identity(_: &PublishedFileIdentity) -> Option<Vec<u8>> {
    None
}

#[cfg(unix)]
pub(crate) fn encode_path(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}

#[cfg(unix)]
pub(crate) fn decode_path(bytes: Vec<u8>) -> Result<PathBuf, StorageError> {
    use std::os::unix::ffi::OsStringExt;
    Ok(std::ffi::OsString::from_vec(bytes).into())
}

#[cfg(windows)]
pub(crate) fn encode_path(path: &Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(windows)]
pub(crate) fn decode_path(bytes: Vec<u8>) -> Result<PathBuf, StorageError> {
    use std::os::windows::ffi::OsStringExt;
    let (words, tail) = bytes.as_chunks::<2>();
    if !tail.is_empty() {
        return Err(StorageError::InvalidLocalMedia);
    }
    let wide: Vec<_> = words.iter().map(|word| u16::from_le_bytes(*word)).collect();
    Ok(std::ffi::OsString::from_wide(&wide).into())
}

type StoredFile = (Vec<u8>, [u8; 8], Vec<u8>);

fn row_file(row: &rusqlite::Row<'_>, offset: usize) -> rusqlite::Result<StoredFile> {
    Ok((row.get(offset)?, row.get(offset + 1)?, row.get(offset + 2)?))
}

fn decode_file(
    (path, size, identity): (Vec<u8>, [u8; 8], Vec<u8>),
) -> Result<LocalMediaFile, StorageError> {
    Ok(LocalMediaFile {
        path: decode_path(path)?,
        size: u64::from_be_bytes(size),
        identity,
    })
}

impl MetadataStore {
    pub fn record_local_media(
        &mut self,
        post: &Post,
        saved: &SavedFile,
    ) -> Result<(), StorageError> {
        let Some(file) = LocalMediaFile::from_saved(saved) else {
            // Unsupported platforms still store the post. On supported platforms
            // a missing snapshot is a metadata failure and retains the download.
            #[cfg(any(target_os = "linux", windows))]
            return Err(StorageError::InvalidLocalMedia);
            #[cfg(not(any(target_os = "linux", windows)))]
            return self.save_post(post);
        };
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        write_post(&tx, post)?;
        insert_file(&tx, &post.id, &file)?;
        tx.commit()?;
        Ok(())
    }

    pub fn local_media_registered(&self, file: &LocalMediaFile) -> Result<bool, StorageError> {
        Ok(self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM local_media WHERE path = ?1 AND identity = ?2)",
            params![encode_path(&file.path), file.identity],
            |row| row.get(0),
        )?)
    }

    pub fn import_local_media(
        &mut self,
        candidates: &[(PostId, LocalMediaFile)],
        ratings: impl Fn(&SiteId) -> RatingSelection,
    ) -> Result<usize, StorageError> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut count = 0;
        for (post, file) in candidates {
            let post = read_post(&tx, post)?.ok_or(StorageError::InvalidLocalMedia)?;
            if !ratings(&post.id.site).allows(post.rating) {
                return Err(StorageError::InvalidLocalMedia);
            }
            validate_binding(&tx, &post.id, file)?;
            count += insert_file(&tx, &post.id, file)?;
        }
        tx.commit()?;
        Ok(count)
    }

    pub fn relink_local_media(
        &mut self,
        entry: &LocalMediaEntry,
        replacement: &LocalMediaFile,
        ratings: impl Fn(&SiteId) -> RatingSelection,
    ) -> Result<(), StorageError> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let post = read_post(&tx, &entry.post.id)?.ok_or(StorageError::InvalidLocalMedia)?;
        if !ratings(&post.id.site).allows(post.rating) {
            return Err(StorageError::InvalidLocalMedia);
        }
        validate_binding(&tx, &post.id, replacement)?;
        let updated = tx.execute(
            "UPDATE local_media SET path = ?1, name = ?2, size = ?3, identity = ?4
             WHERE id = ?5 AND path = ?6 AND identity = ?7",
            params![
                encode_path(&replacement.path),
                file_name(replacement)?,
                replacement.size.to_be_bytes(),
                replacement.identity,
                entry.id,
                encode_path(&entry.file.path),
                entry.file.identity
            ],
        )?;
        if updated != 1 {
            return Err(StorageError::InvalidLocalMedia);
        }
        tx.commit()?;
        Ok(())
    }

    /// Remove only the listed bindings, retaining posts, bookmarks and other copies.
    /// Run any disk operation only after all SQL changes succeed, before commit.
    pub fn remove_local_media(
        &mut self,
        entries: &[LocalMediaEntry],
        ratings: impl Fn(&SiteId) -> RatingSelection,
        before_commit: impl FnOnce() -> bool,
    ) -> Result<(), StorageError> {
        if entries.is_empty() {
            return Err(StorageError::InvalidLocalMedia);
        }
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        for entry in entries {
            let post = read_post(&tx, &entry.post.id)?.ok_or(StorageError::InvalidLocalMedia)?;
            if !ratings(&post.id.site).allows(post.rating) {
                return Err(StorageError::InvalidLocalMedia);
            }
            let removed = tx.execute(
                "DELETE FROM local_media WHERE id = ?1 AND site = ?2 AND number = ?3
                 AND path = ?4 AND identity = ?5 AND size = ?6",
                params![
                    entry.id,
                    post.id.site.as_str(),
                    post.id.number.to_be_bytes(),
                    encode_path(&entry.file.path),
                    entry.file.identity,
                    entry.file.size.to_be_bytes()
                ],
            )?;
            if removed != 1 {
                return Err(StorageError::InvalidLocalMedia);
            }
        }
        if !before_commit() {
            return Err(StorageError::InvalidLocalMedia);
        }
        tx.commit()?;
        Ok(())
    }

    pub fn local_media_page(
        &mut self,
        query: &str,
        before: Option<i64>,
        limit: usize,
        ratings: impl Fn(&SiteId) -> RatingSelection,
    ) -> Result<Vec<LocalMediaEntry>, StorageError> {
        let tx = self.connection.transaction()?;
        let mut stmt = tx.prepare(
            "SELECT m.id, m.site, m.number, m.path, m.size, m.identity, p.rating
             FROM local_media m JOIN posts p USING (site, number)
             WHERE (?1 IS NULL OR m.id < ?1)
               AND (instr(lower(m.name), lower(?2)) > 0 OR ?2 = '' OR EXISTS (
                   SELECT 1 FROM post_tags t WHERE t.site = m.site AND t.number = m.number
                       AND instr(lower(t.tag), lower(?2)) > 0))
             ORDER BY m.id DESC",
        )?;
        let mut rows = stmt.query((before, query.trim()))?;
        let mut entries = Vec::new();
        while entries.len() < limit {
            let Some(row) = rows.next()? else { break };
            let site = SiteId::new(&row.get::<_, String>(1)?)
                .map_err(|_| StorageError::InvalidMetadata)?;
            if !ratings(&site).allows(parse_rating(&row.get::<_, String>(6)?)?) {
                continue;
            }
            let post_id = PostId {
                site,
                number: u64::from_be_bytes(row.get(2)?),
            };
            let post = read_post(&tx, &post_id)?.ok_or(StorageError::InvalidMetadata)?;
            entries.push(LocalMediaEntry {
                id: row.get(0)?,
                post,
                file: decode_file(row_file(row, 3)?)?,
            });
        }
        Ok(entries)
    }

    pub fn local_media_entry(
        &mut self,
        id: i64,
        ratings: impl Fn(&SiteId) -> RatingSelection,
    ) -> Result<Option<LocalMediaEntry>, StorageError> {
        let tx = self.connection.transaction()?;
        let row = tx
            .query_row(
                "SELECT site, number, path, size, identity FROM local_media WHERE id = ?1",
                [id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, [u8; 8]>(1)?,
                        row_file(row, 2)?,
                    ))
                },
            )
            .optional()?;
        let Some((site, number, file)) = row else {
            return Ok(None);
        };
        let site = SiteId::new(&site).map_err(|_| StorageError::InvalidMetadata)?;
        let post = read_post(
            &tx,
            &PostId {
                site,
                number: u64::from_be_bytes(number),
            },
        )?
        .ok_or(StorageError::InvalidMetadata)?;
        if !ratings(&post.id.site).allows(post.rating) {
            return Ok(None);
        }
        Ok(Some(LocalMediaEntry {
            id,
            post,
            file: decode_file(file)?,
        }))
    }
}

fn validate_binding(
    tx: &Connection,
    post: &PostId,
    file: &LocalMediaFile,
) -> Result<(), StorageError> {
    file.open_matching()
        .map_err(|_| StorageError::InvalidLocalMedia)?;
    // The device and file ID precede the change times in both identity formats.
    let physical = match file.identity.first() {
        Some(1) => 17,
        Some(2) => 25,
        _ => return Err(StorageError::InvalidLocalMedia),
    };
    let mut list = tx.prepare(
        "SELECT path FROM local_media WHERE substr(identity, 1, ?1) = ?2
         AND (site != ?3 OR number != ?4)",
    )?;
    let mut rows = list.query(params![
        physical as i64,
        file.identity
            .get(..physical)
            .ok_or(StorageError::InvalidLocalMedia)?,
        post.site.as_str(),
        post.number.to_be_bytes()
    ])?;
    while let Some(row) = rows.next()? {
        let path = decode_path(row.get(0)?)?;
        if open_regular(&path).is_ok_and(|handle| file.matches(&handle).unwrap_or(false)) {
            return Err(StorageError::InvalidLocalMedia);
        }
    }
    Ok(())
}

fn file_name(file: &LocalMediaFile) -> Result<std::borrow::Cow<'_, str>, StorageError> {
    file.path
        .file_name()
        .map(|name| name.to_string_lossy())
        .ok_or(StorageError::InvalidLocalMedia)
}

fn insert_file(
    tx: &Connection,
    post: &PostId,
    file: &LocalMediaFile,
) -> Result<usize, StorageError> {
    let name = file_name(file)?;
    let path = encode_path(&file.path);
    let number = post.number.to_be_bytes();
    let inserted = tx.execute(
        "INSERT INTO local_media(site, number, path, name, size, identity)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT(path, identity) DO NOTHING",
        params![
            post.site.as_str(),
            number,
            path,
            name,
            file.size.to_be_bytes(),
            file.identity
        ],
    )?;
    if inserted == 0 {
        let same_post: bool = tx.query_row(
            "SELECT site = ?3 AND number = ?4 FROM local_media WHERE path = ?1 AND identity = ?2",
            params![path, file.identity, post.site.as_str(), number],
            |row| row.get(0),
        )?;
        if !same_post {
            return Err(StorageError::InvalidLocalMedia);
        }
    }
    Ok(inserted)
}
