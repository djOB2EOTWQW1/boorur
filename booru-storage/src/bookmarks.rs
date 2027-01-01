use crate::{
    MetadataStore, StorageError,
    bookmark_exchange::BookmarkMetadata,
    bookmark_media::write_thumbnail,
    posts::{parse_rating, rating_name},
};
use booru_core::{BookmarkFolderId, BookmarkRule, Post, PostId, RatingSelection, SiteId, Tag};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use std::collections::HashSet;
use thiserror::Error;

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum BookmarkError {
    #[error("bookmark confirmation was revoked")]
    Revoked,
    #[error("invalid bookmark data")]
    InvalidData,
    #[error("bookmark folder or post does not exist")]
    Missing,
    #[error("bookmark folder move would create a cycle")]
    Cycle,
    #[error("unsupported or oversized bookmark thumbnail")]
    InvalidThumbnail,
    #[error("bookmark storage error")]
    Storage(#[from] StorageError),
    #[error("bookmark database error")]
    Sqlite(#[from] rusqlite::Error),
    #[error("invalid bookmark document")]
    Json(#[from] serde_json::Error),
    #[error("bookmark file error")]
    Io(#[from] std::io::Error),
    #[error("unsupported bookmark exchange version {0}")]
    Version(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookmarkFolder {
    pub id: BookmarkFolderId,
    pub parent: Option<BookmarkFolderId>,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookmarkView {
    All,
    Unsorted,
    Folder(BookmarkFolderId),
}

impl MetadataStore {
    pub fn add_bookmark_member(
        &self,
        id: &PostId,
        folder: BookmarkFolderId,
    ) -> Result<(), BookmarkError> {
        insert_member(&self.connection, &folder.to_string(), id)
    }
    pub fn bookmark_counts(
        &self,
        ratings: impl Fn(&SiteId) -> RatingSelection,
    ) -> Result<
        (
            usize,
            usize,
            std::collections::HashMap<BookmarkFolderId, usize>,
        ),
        BookmarkError,
    > {
        let mut q=self.connection.prepare("SELECT p.site,p.number,p.rating,m.folder FROM bookmark_posts p LEFT JOIN bookmark_members m USING(site,number) ORDER BY p.site,p.number")?;
        let mut rows = q.query([])?;
        let mut last = None;
        let mut all = 0;
        let mut unsorted = 0;
        let mut counts = std::collections::HashMap::new();
        while let Some(row) = rows.next()? {
            let id = post_key(row.get(0)?, row.get(1)?)?;
            if !ratings(&id.site).allows(parse_rating(&row.get::<_, String>(2)?)?) {
                continue;
            }
            if last.as_ref() != Some(&id) {
                all += 1;
                last = Some(id);
            }
            if let Some(f) = row.get::<_, Option<String>>(3)? {
                *counts.entry(parse_folder(&f)?).or_default() += 1;
            } else {
                unsorted += 1;
            }
        }
        Ok((all, unsorted, counts))
    }
    pub fn create_bookmark_folder(
        &mut self,
        parent: Option<BookmarkFolderId>,
        name: &str,
    ) -> Result<BookmarkFolderId, BookmarkError> {
        let tx = self.bookmark_write()?;
        let id = create_folder(&tx, parent, name)?;
        tx.commit()?;
        Ok(id)
    }

    pub fn rename_bookmark_folder(
        &self,
        id: BookmarkFolderId,
        name: &str,
    ) -> Result<(), BookmarkError> {
        changed(self.connection.execute(
            "UPDATE bookmark_folders SET name=?2 WHERE id=?1",
            (id.to_string(), folder_name(name)?),
        )?)
    }

    pub fn bookmark_auto_add_folders(&self) -> Result<Vec<BookmarkFolderId>, BookmarkError> {
        let mut query = self
            .connection
            .prepare("SELECT id FROM bookmark_folders WHERE auto_add = 1 ORDER BY id")?;
        query
            .query_map([], |row| row.get::<_, String>(0))?
            .map(|row| BookmarkFolderId::parse(&row?).map_err(|_| BookmarkError::InvalidData))
            .collect()
    }

    pub fn set_bookmark_auto_add(
        &self,
        id: BookmarkFolderId,
        enabled: bool,
    ) -> Result<(), BookmarkError> {
        changed(self.connection.execute(
            "UPDATE bookmark_folders SET auto_add=?2 WHERE id=?1",
            (id.to_string(), enabled),
        )?)
    }

    pub fn bookmark_folders(&self) -> Result<Vec<BookmarkFolder>, BookmarkError> {
        all_folders(&self.connection)
    }

    pub fn move_bookmark_folder(
        &mut self,
        id: BookmarkFolderId,
        parent: Option<BookmarkFolderId>,
        index: usize,
    ) -> Result<(), BookmarkError> {
        let id = id.to_string();
        let parent = parent.map(|id| id.to_string());
        let tx = self.bookmark_write()?;
        require_folder(&tx, &id)?;
        if let Some(parent) = &parent {
            require_folder(&tx, parent)?;
            let cycle: bool = tx.query_row(
                "WITH RECURSIVE ancestors(id) AS (
                   SELECT ?1 UNION SELECT f.parent FROM bookmark_folders f JOIN ancestors a ON f.id=a.id
                 ) SELECT EXISTS(SELECT 1 FROM ancestors WHERE id=?2)", (parent, &id), |row| row.get(0),
            )?;
            if cycle {
                return Err(BookmarkError::Cycle);
            }
        }
        let mut siblings = siblings(&tx, parent.as_deref())?;
        siblings.retain(|sibling| sibling != &id);
        siblings.insert(index.min(siblings.len()), id);
        place_folders(&tx, parent.as_deref(), &siblings)?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_bookmark_folder(&mut self, id: BookmarkFolderId) -> Result<(), BookmarkError> {
        let id = id.to_string();
        let tx = self.bookmark_write()?;
        let parent = tx
            .query_row(
                "SELECT parent FROM bookmark_folders WHERE id=?1",
                [&id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .ok_or(BookmarkError::Missing)?;
        let mut siblings = siblings(&tx, parent.as_deref())?;
        let index = siblings
            .iter()
            .position(|sibling| sibling == &id)
            .ok_or(BookmarkError::Missing)?;
        siblings.splice(index..=index, self::siblings(&tx, Some(&id))?);
        place_folders(&tx, parent.as_deref(), &siblings)?;
        tx.execute("DELETE FROM bookmark_folders WHERE id=?1", [&id])?;
        tx.commit()?;
        Ok(())
    }

    /// Save a snapshot and replace its folder selection in one transaction.
    /// Returns true only on the first insertion.
    pub fn save_bookmark(
        &mut self,
        post: &Post,
        folders: &[BookmarkFolderId],
        thumbnail: Option<&[u8]>,
    ) -> Result<bool, BookmarkError> {
        self.save_bookmark_draft(post, folders, &[], thumbnail)
    }
    pub fn bookmark_memberships(
        &self,
        id: &PostId,
    ) -> Result<Vec<BookmarkFolderId>, BookmarkError> {
        let mut q = self
            .connection
            .prepare("SELECT folder FROM bookmark_members WHERE site=?1 AND number=?2")?;
        q.query_map((id.site.as_str(), id.number.to_be_bytes()), |r| {
            r.get::<_, String>(0)
        })?
        .map(|s| parse_folder(&s?))
        .collect()
    }
    pub fn bookmark_post(
        &self,
        id: &PostId,
        ratings: impl Fn(&SiteId) -> RatingSelection,
    ) -> Result<Option<Post>, BookmarkError> {
        let row: Option<(String, String)> = self
            .connection
            .query_row(
                "SELECT rating, metadata FROM bookmark_posts WHERE site=?1 AND number=?2",
                (id.site.as_str(), id.number.to_be_bytes()),
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((rating, metadata)) = row else {
            return Ok(None);
        };
        let rating = parse_rating(&rating)?;
        if !ratings(&id.site).allows(rating) {
            return Ok(None);
        }
        Ok(Some(
            serde_json::from_str::<BookmarkMetadata>(&metadata)?.into_post(id.clone(), rating)?,
        ))
    }

    pub fn bookmark_allowed(
        &self,
        id: &PostId,
        ratings: impl Fn(&SiteId) -> RatingSelection,
    ) -> Result<bool, BookmarkError> {
        let value = self
            .connection
            .query_row(
                "SELECT rating FROM bookmark_posts WHERE site=?1 AND number=?2",
                (id.site.as_str(), id.number.to_be_bytes()),
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        Ok(match value {
            Some(r) => ratings(&id.site).allows(parse_rating(&r)?),
            None => false,
        })
    }

    pub fn place_relative(
        &mut self,
        id: &PostId,
        view: BookmarkView,
        target: &PostId,
    ) -> Result<(), BookmarkError> {
        let tx = self.bookmark_write()?;
        place_at(&tx, id, view, 0, Some(target))?;
        tx.commit()?;
        Ok(())
    }
    pub fn save_bookmark_draft(
        &mut self,
        post: &Post,
        folders: &[BookmarkFolderId],
        drafts: &[String],
        thumbnail: Option<&[u8]>,
    ) -> Result<bool, BookmarkError> {
        self.save_bookmark_checked(post, folders, drafts, thumbnail, || Some(()))
    }

    /// The caller can revoke confirmation during the write. Only the final
    /// SQLite commit needs the returned authorization guard.
    pub fn save_bookmark_checked<G>(
        &mut self,
        post: &Post,
        folders: &[BookmarkFolderId],
        drafts: &[String],
        thumbnail: Option<&[u8]>,
        authorize: impl FnOnce() -> Option<G>,
    ) -> Result<bool, BookmarkError> {
        let tx = self.bookmark_write()?;
        let mut folders = folders.to_vec();
        for name in drafts {
            folders.push(create_folder(&tx, None, name)?);
        }
        let inserted = insert_post(&tx, post)?;
        let key = (post.id.site.as_str(), post.id.number.to_be_bytes());
        if !inserted {
            let rating = rating_name(post.rating);
            tx.execute(
                "DELETE FROM bookmark_media WHERE site=?1 AND number=?2
                 AND EXISTS(SELECT 1 FROM bookmark_posts WHERE site=?1 AND number=?2 AND rating<>?3)",
                (key.0, key.1, rating),
            )?;
            tx.execute(
                "UPDATE bookmark_posts SET rating=?3,metadata=?4 WHERE site=?1 AND number=?2",
                (
                    key.0,
                    key.1,
                    rating,
                    serde_json::to_string(&BookmarkMetadata::from(post))?,
                ),
            )?;
        }
        if let Some(bytes) = thumbnail {
            write_thumbnail(&tx, &post.id, bytes)?;
        }
        let desired: HashSet<_> = folders.iter().map(ToString::to_string).collect();
        let mut query =
            tx.prepare("SELECT folder FROM bookmark_members WHERE site=?1 AND number=?2")?;
        let existing = query
            .query_map(key, |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        drop(query);
        for folder in existing {
            if !desired.contains(&folder) {
                tx.execute(
                    "DELETE FROM bookmark_members WHERE folder=?1 AND site=?2 AND number=?3",
                    (folder, key.0, key.1),
                )?;
            }
        }
        for folder in folders {
            insert_member(&tx, &folder.to_string(), &post.id)?;
        }
        let _authorization = authorize().ok_or(BookmarkError::Revoked)?;
        tx.commit()?;
        Ok(inserted)
    }

    pub fn delete_bookmark(&self, id: &PostId) -> Result<(), BookmarkError> {
        changed(self.connection.execute(
            "DELETE FROM bookmark_posts WHERE site=?1 AND number=?2",
            (id.site.as_str(), id.number.to_be_bytes()),
        )?)
    }

    pub fn bookmark_list(
        &self,
        view: BookmarkView,
        ratings: impl Fn(&SiteId) -> RatingSelection,
    ) -> Result<Vec<Post>, BookmarkError> {
        Ok(self
            .bookmark_page(view, ratings, false, "", 0, usize::MAX)?
            .0)
    }

    /// Stream ordered keys. A tag search inspects one allowed snapshot at a
    /// time. With no filter, only the requested page needs metadata.
    pub fn bookmark_page(
        &self,
        view: BookmarkView,
        ratings: impl Fn(&SiteId) -> RatingSelection,
        recent: bool,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<(Vec<Post>, usize), BookmarkError> {
        let mut posts = Vec::new();
        let total = scan_bookmarks(
            &self.connection,
            view,
            ratings,
            recent,
            query,
            offset..offset.saturating_add(limit),
            |_, post| posts.extend(post),
        )?;
        Ok((posts, total))
    }

    pub fn bookmark_keys(
        &self,
        view: BookmarkView,
        ratings: impl Fn(&SiteId) -> RatingSelection,
        query: &str,
    ) -> Result<Vec<PostId>, BookmarkError> {
        let mut keys = Vec::new();
        scan_bookmarks(
            &self.connection,
            view,
            ratings,
            false,
            query,
            0..0,
            |id, _| {
                keys.push(id);
            },
        )?;
        Ok(keys)
    }

    /// Apply a frozen selection only while all entries still match its scope.
    pub fn remove_bookmarks_checked<A>(
        &mut self,
        view: BookmarkView,
        ratings: impl Fn(&SiteId) -> RatingSelection,
        query: &str,
        keys: &[PostId],
        from_folder: bool,
        authorize: impl FnOnce() -> Option<A>,
    ) -> Result<(), BookmarkError> {
        let folder = match (from_folder, view) {
            (true, BookmarkView::Folder(folder)) => Some(folder.to_string()),
            (true, _) => return Err(BookmarkError::InvalidData),
            (false, _) => None,
        };
        let mut pending: HashSet<_> = keys.iter().collect();
        if pending.is_empty() || pending.len() != keys.len() {
            return Err(BookmarkError::InvalidData);
        }
        let tx = self.bookmark_write()?;
        scan_bookmarks(&tx, view, ratings, false, query, 0..0, |id, _| {
            pending.remove(&id);
        })?;
        if !pending.is_empty() {
            return Err(BookmarkError::Missing);
        }
        {
            let sql = if folder.is_some() {
                "DELETE FROM bookmark_members WHERE site=?1 AND number=?2 AND folder=?3"
            } else {
                "DELETE FROM bookmark_posts WHERE site=?1 AND number=?2"
            };
            let mut statement = tx.prepare(sql)?;
            for id in keys {
                let key = (id.site.as_str(), id.number.to_be_bytes());
                let count = if let Some(folder) = &folder {
                    statement.execute((key.0, key.1, folder))?
                } else {
                    statement.execute(key)?
                };
                changed(count)?;
            }
        }
        let _authorization = authorize().ok_or(BookmarkError::Revoked)?;
        tx.commit()?;
        Ok(())
    }

    /// Reorder within the selected library view.
    pub fn reorder_bookmark(
        &mut self,
        id: &PostId,
        view: BookmarkView,
        index: usize,
    ) -> Result<(), BookmarkError> {
        let tx = self.bookmark_write()?;
        place_bookmark(&tx, id, view, index)?;
        tx.commit()?;
        Ok(())
    }

    /// Move one membership and place the post at the destination index.
    /// Use None for an Unsorted source or destination. Other links are preserved.
    pub fn move_bookmark(
        &mut self,
        id: &PostId,
        from: Option<BookmarkFolderId>,
        to: Option<BookmarkFolderId>,
        index: usize,
    ) -> Result<(), BookmarkError> {
        let tx = self.bookmark_write()?;
        if from.is_none() && has_memberships(&tx, id)? {
            return Err(BookmarkError::Missing);
        }
        if from != to {
            if let Some(from) = from {
                changed(tx.execute(
                    "DELETE FROM bookmark_members WHERE folder=?1 AND site=?2 AND number=?3",
                    (from.to_string(), id.site.as_str(), id.number.to_be_bytes()),
                )?)?;
            }
            if let Some(to) = to {
                insert_member(&tx, &to.to_string(), id)?;
            }
        }
        if let Some(folder) = to {
            place_bookmark(&tx, id, BookmarkView::Folder(folder), index)?;
        } else if !has_memberships(&tx, id)? {
            place_bookmark(&tx, id, BookmarkView::Unsorted, index)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn set_bookmark_cover(
        &mut self,
        folder: BookmarkFolderId,
        post: Option<&PostId>,
    ) -> Result<(), BookmarkError> {
        let tx = self.bookmark_write()?;
        write_cover(&tx, &folder.to_string(), post)?;
        tx.commit()?;
        Ok(())
    }

    pub fn set_bookmark_rule(
        &self,
        rule: &BookmarkRule,
        enabled: bool,
    ) -> Result<(), BookmarkError> {
        let folder = rule.folder.to_string();
        if enabled {
            insert_rule(&self.connection, rule)?;
        } else {
            self.connection.execute(
                "DELETE FROM bookmark_rules WHERE folder=?1 AND site=?2 AND tag=?3",
                (folder, rule_site(rule), rule.tag.as_str()),
            )?;
        }
        Ok(())
    }

    pub fn bookmark_rules(&self) -> Result<Vec<BookmarkRule>, BookmarkError> {
        all_rules(&self.connection)
    }

    pub(crate) fn bookmark_write(&mut self) -> Result<Transaction<'_>, BookmarkError> {
        Ok(self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?)
    }
}

fn scan_bookmarks(
    conn: &Connection,
    view: BookmarkView,
    ratings: impl Fn(&SiteId) -> RatingSelection,
    recent: bool,
    query: &str,
    page: std::ops::Range<usize>,
    mut visit: impl FnMut(PostId, Option<Post>),
) -> Result<usize, BookmarkError> {
    let (join, filter, folder, order) = match view {
        BookmarkView::All => ("", "", None, "p.position"),
        BookmarkView::Unsorted => (
            "",
            "WHERE NOT EXISTS(SELECT 1 FROM bookmark_members m WHERE m.site=p.site AND m.number=p.number)",
            None,
            "p.position",
        ),
        BookmarkView::Folder(f) => (
            "JOIN bookmark_members m USING(site,number)",
            "WHERE m.folder=?1",
            Some(f.to_string()),
            "m.position",
        ),
    };
    let (serial, order) = if recent {
        ("JOIN bookmark_added a USING(site,number)", "a.serial DESC")
    } else {
        ("", order)
    };
    let sql = format!(
        "SELECT p.site,p.number,p.rating FROM bookmark_posts p {join} {serial} {filter} ORDER BY {order},p.site,p.number"
    );
    let needle = query.trim().to_lowercase();
    let mut keys = conn.prepare(&sql)?;
    let mut snapshots =
        conn.prepare("SELECT metadata FROM bookmark_posts WHERE site=?1 AND number=?2")?;
    let mut rows = keys.query(rusqlite::params_from_iter(folder))?;
    let mut total = 0;
    while let Some(row) = rows.next()? {
        let id = post_key(row.get(0)?, row.get(1)?)?;
        let rating = parse_rating(&row.get::<_, String>(2)?)?;
        if !ratings(&id.site).allows(rating) {
            continue;
        }
        let include = page.contains(&total);
        let mut item = None;
        if include || !needle.is_empty() {
            let raw: String =
                snapshots.query_row((id.site.as_str(), id.number.to_be_bytes()), |r| r.get(0))?;
            let metadata: BookmarkMetadata = serde_json::from_str(&raw)?;
            let post = metadata.into_post(id.clone(), rating)?;
            if !needle.is_empty()
                && !format!("{}:{}", id.site, id.number).contains(&needle)
                && !post
                    .tags
                    .iter()
                    .any(|tag| tag.as_str().to_lowercase().contains(&needle))
            {
                continue;
            }
            if include {
                item = Some(post);
            }
        }
        visit(id, item);
        total += 1;
    }
    Ok(total)
}

fn has_memberships(conn: &Connection, id: &PostId) -> Result<bool, BookmarkError> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM bookmark_members WHERE site=?1 AND number=?2)",
        (id.site.as_str(), id.number.to_be_bytes()),
        |row| row.get(0),
    )?)
}

fn place_bookmark(
    conn: &Connection,
    id: &PostId,
    view: BookmarkView,
    index: usize,
) -> Result<(), BookmarkError> {
    place_at(conn, id, view, index, None)
}
fn place_at(
    conn: &Connection,
    id: &PostId,
    view: BookmarkView,
    index: usize,
    target: Option<&PostId>,
) -> Result<(), BookmarkError> {
    let (select, folder) = match view {
        BookmarkView::All => (
            "SELECT site,number,position FROM bookmark_posts ORDER BY position,site,number",
            None,
        ),
        BookmarkView::Unsorted => (
            "SELECT site,number,position FROM bookmark_posts p
             WHERE NOT EXISTS(SELECT 1 FROM bookmark_members WHERE site=p.site AND number=p.number)
             ORDER BY position,site,number",
            None,
        ),
        BookmarkView::Folder(folder) => (
            "SELECT site,number,position FROM bookmark_members WHERE folder=?1 ORDER BY position,site,number",
            Some(folder.to_string()),
        ),
    };
    let mut query = conn.prepare(select)?;
    let (mut keys, slots): (Vec<_>, Vec<_>) = query
        .query_map(rusqlite::params_from_iter(folder.iter()), |row| {
            Ok((
                (row.get::<_, String>(0)?, row.get::<_, [u8; 8]>(1)?),
                row.get::<_, i64>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .unzip();
    let old = keys
        .iter()
        .position(|key| key.0 == id.site.as_str() && key.1 == id.number.to_be_bytes())
        .ok_or(BookmarkError::Missing)?;
    let index = if let Some(t) = target {
        keys.iter()
            .position(|k| k.0 == t.site.as_str() && k.1 == t.number.to_be_bytes())
            .ok_or(BookmarkError::Missing)?
    } else {
        index
    };
    let key = keys.remove(old);
    keys.insert(index.min(keys.len()), key);
    if let Some(folder) = folder {
        let mut statement = conn.prepare(
            "UPDATE bookmark_members SET position=?1 WHERE site=?2 AND number=?3 AND folder=?4",
        )?;
        for (position, (site, number)) in slots.into_iter().zip(keys) {
            statement.execute((position, site, number, &folder))?;
        }
    } else {
        let mut statement =
            conn.prepare("UPDATE bookmark_posts SET position=?1 WHERE site=?2 AND number=?3")?;
        for (position, (site, number)) in slots.into_iter().zip(keys) {
            statement.execute((position, site, number))?;
        }
    }
    Ok(())
}

pub(crate) fn folder_name(name: &str) -> Result<&str, BookmarkError> {
    let name = name.trim();
    if name.is_empty() || name.chars().any(char::is_control) {
        return Err(BookmarkError::InvalidData);
    }
    Ok(name)
}

fn changed(count: usize) -> Result<(), BookmarkError> {
    if count == 0 {
        return Err(BookmarkError::Missing);
    }
    Ok(())
}

pub(crate) fn parse_folder(value: &str) -> Result<BookmarkFolderId, BookmarkError> {
    BookmarkFolderId::parse(value).map_err(|_| BookmarkError::InvalidData)
}

pub(crate) fn post_key(site: String, number: [u8; 8]) -> Result<PostId, BookmarkError> {
    Ok(PostId {
        site: SiteId::new(&site).map_err(|_| BookmarkError::InvalidData)?,
        number: u64::from_be_bytes(number),
    })
}

fn require_folder(conn: &Connection, folder: &str) -> Result<(), BookmarkError> {
    conn.query_row(
        "SELECT 1 FROM bookmark_folders WHERE id=?1",
        [folder],
        |_| Ok(()),
    )
    .optional()?
    .ok_or(BookmarkError::Missing)
}

fn siblings(conn: &Connection, parent: Option<&str>) -> Result<Vec<String>, BookmarkError> {
    Ok(conn
        .prepare("SELECT id FROM bookmark_folders WHERE parent IS ?1 ORDER BY position,id")?
        .query_map([parent], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

fn place_folders(
    conn: &Connection,
    parent: Option<&str>,
    ids: &[String],
) -> Result<(), BookmarkError> {
    let mut statement =
        conn.prepare("UPDATE bookmark_folders SET parent=?1, position=?2 WHERE id=?3")?;
    for (position, id) in (0_i64..).zip(ids) {
        statement.execute((parent, position, id))?;
    }
    Ok(())
}

pub(crate) fn all_folders(conn: &Connection) -> Result<Vec<BookmarkFolder>, BookmarkError> {
    let mut query =
        conn.prepare("SELECT id,parent,name FROM bookmark_folders ORDER BY parent,position,id")?;
    let mut rows = query.query([])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(BookmarkFolder {
            id: parse_folder(&row.get::<_, String>(0)?)?,
            parent: row
                .get::<_, Option<String>>(1)?
                .as_deref()
                .map(parse_folder)
                .transpose()?,
            name: row.get(2)?,
        });
    }
    Ok(out)
}

pub(crate) fn insert_post(conn: &Connection, post: &Post) -> Result<bool, BookmarkError> {
    Ok(conn.execute(
        "INSERT INTO bookmark_posts(site,number,position,rating,metadata)
         VALUES(?1,?2,(SELECT COALESCE(MAX(position)+1,0) FROM bookmark_posts),?3,?4)
         ON CONFLICT(site,number) DO NOTHING",
        params![
            post.id.site.as_str(),
            post.id.number.to_be_bytes(),
            rating_name(post.rating),
            serde_json::to_string(&BookmarkMetadata::from(post))?
        ],
    )? == 1)
}

pub(crate) fn insert_member(
    conn: &Connection,
    folder: &str,
    id: &PostId,
) -> Result<(), BookmarkError> {
    conn.execute(
        "INSERT INTO bookmark_members(folder,site,number,position)
         VALUES(?1,?2,?3,(SELECT COALESCE(MAX(position)+1,0) FROM bookmark_members WHERE folder=?1))
         ON CONFLICT(folder,site,number) DO NOTHING",
        (folder, id.site.as_str(), id.number.to_be_bytes()),
    )?;
    Ok(())
}

pub(crate) fn write_cover(
    conn: &Connection,
    folder: &str,
    post: Option<&PostId>,
) -> Result<(), BookmarkError> {
    let key = post.map(|id| (id.site.as_str(), id.number.to_be_bytes()));
    changed(conn.execute(
        "UPDATE bookmark_folders SET cover_site=?2, cover_number=?3 WHERE id=?1
         AND (?2 IS NULL OR EXISTS(SELECT 1 FROM bookmark_members WHERE folder=?1 AND site=?2 AND number=?3))",
        (folder, key.map(|(site, _)| site), key.map(|(_, number)| number)),
    )?)
}

fn rule_site(rule: &BookmarkRule) -> &str {
    rule.site.as_ref().map_or("", SiteId::as_str)
}

pub(crate) fn insert_rule(conn: &Connection, rule: &BookmarkRule) -> Result<(), BookmarkError> {
    conn.execute(
        "INSERT INTO bookmark_rules(folder,site,tag) VALUES(?1,?2,?3)
                  ON CONFLICT(folder,site,tag) DO NOTHING",
        (rule.folder.to_string(), rule_site(rule), rule.tag.as_str()),
    )?;
    Ok(())
}

pub(crate) fn all_rules(conn: &Connection) -> Result<Vec<BookmarkRule>, BookmarkError> {
    let mut query =
        conn.prepare("SELECT folder,site,tag FROM bookmark_rules ORDER BY folder,site,tag")?;
    let mut rows = query.query([])?;
    let mut rules = Vec::new();
    while let Some(row) = rows.next()? {
        let site: String = row.get(1)?;
        rules.push(BookmarkRule {
            folder: parse_folder(&row.get::<_, String>(0)?)?,
            site: if site.is_empty() {
                None
            } else {
                Some(SiteId::new(&site).map_err(|_| BookmarkError::InvalidData)?)
            },
            tag: Tag::new(row.get::<_, String>(2)?.as_str())
                .map_err(|_| BookmarkError::InvalidData)?,
        });
    }
    Ok(rules)
}

impl booru_core::BookmarkStore for MetadataStore {
    type Error = BookmarkError;

    fn rules(&self) -> Result<Vec<BookmarkRule>, Self::Error> {
        self.bookmark_rules()
    }

    fn save(
        &mut self,
        post: &Post,
        folders: &[BookmarkFolderId],
        thumbnail: Option<&[u8]>,
    ) -> Result<bool, Self::Error> {
        self.save_bookmark(post, folders, thumbnail)
    }
}

fn create_folder(
    tx: &Connection,
    parent: Option<BookmarkFolderId>,
    name: &str,
) -> Result<BookmarkFolderId, BookmarkError> {
    let name = folder_name(name)?;

    let parent = parent.map(|id| id.to_string());
    if let Some(parent) = &parent {
        require_folder(tx, parent)?;
    }
    let id: String = tx.query_row(
        "INSERT INTO bookmark_folders(id,parent,name,position,auto_add)
             VALUES(lower(hex(randomblob(16))),?1,?2,
                (SELECT COALESCE(MAX(position)+1,0) FROM bookmark_folders WHERE parent IS ?1),1)
             RETURNING id",
        (parent, name),
        |row| row.get(0),
    )?;
    let id = parse_folder(&id)?;
    Ok(id)
}
