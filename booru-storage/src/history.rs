//! One history per application session. Times are Unix seconds.
use crate::{AppPaths, HistoryPolicy, StorageError};
use booru_core::{AppFacade, Privacy, SessionId, SiteId, Tag};
use rusqlite::Connection;
type Result<T> = std::result::Result<T, StorageError>;

#[derive(Clone)]
pub struct RecentSearch {
    pub site: SiteId,
    pub tags: Vec<Tag>,
    pub timestamp: i64,
}

pub struct History {
    db: Connection,
    _lease: Option<std::sync::Arc<std::fs::File>>,
    policy: HistoryPolicy,
    session: Vec<RecentSearch>,
}

impl History {
    pub fn open(paths: &AppPaths, policy: HistoryPolicy, now: i64) -> Result<Self> {
        std::fs::create_dir_all(paths.data_dir()).map_err(|source| {
            StorageError::DataDirectory {
                path: paths.data_dir().into(),
                source,
            }
        })?;
        let db = Connection::open(paths.history_file())?;
        match db.pragma_query_value(None,"user_version",|row|row.get::<_,i32>(0))? {
 0=>db.execute_batch("BEGIN IMMEDIATE;
 CREATE TABLE recent(site TEXT NOT NULL, query TEXT NOT NULL, stamp INTEGER NOT NULL, PRIMARY KEY(site,query));
 CREATE TABLE favorites(site TEXT NOT NULL, tag TEXT NOT NULL, PRIMARY KEY(site,tag));
 PRAGMA user_version=1; COMMIT;")?,
 1=>(),
 v=>return Err(StorageError::UnsupportedVersion(v))
 }
        let h = Self {
            db,
            _lease: paths.lease.clone(),
            policy,
            session: vec![],
        };
        h.prune(now)?;
        Ok(h)
    }

    fn prune(&self, now: i64) -> Result<()> {
        use HistoryPolicy::*;
        let days = match self.policy {
            Never | Session => {
                self.db.execute("DELETE FROM recent", [])?;
                return Ok(());
            }
            Forever => return Ok(()),
            Days7 => 7,
            Days30 => 30,
            Days90 => 90,
        };
        if let Some(cutoff) = now.checked_sub(days * 86400) {
            self.db
                .execute("DELETE FROM recent WHERE stamp<=?", [cutoff])?;
        }
        Ok(())
    }

    /// Call once on search submission, never on edits, pagination or resume.
    pub fn record_search(&mut self, app: &AppFacade, id: SessionId, now: i64) -> Result<()> {
        if self.policy == HistoryPolicy::Never || app.privacy(id) != Some(Privacy::Normal) {
            return Ok(());
        }
        let Some(d) = app.session_draft(id) else {
            return Ok(());
        };
        let tags = d.query.tags;
        if tags.is_empty() {
            return Ok(());
        }
        if self.policy == HistoryPolicy::Session {
            self.session.retain(|r| r.site != d.site || r.tags != tags);
            self.session.insert(
                0,
                RecentSearch {
                    site: d.site,
                    tags,
                    timestamp: now,
                },
            );
        } else {
            self.prune(now)?;
            let query = tags.iter().map(Tag::as_str).collect::<Vec<_>>().join(" ");
            self.db.execute(
                "INSERT OR REPLACE INTO recent VALUES(?,?,?)",
                (d.site.as_str(), query, now),
            )?;
        }
        Ok(())
    }

    pub fn recent(&mut self, now: i64) -> Result<Vec<RecentSearch>> {
        if self.policy == HistoryPolicy::Session {
            return Ok(self.session.clone());
        }
        if self.policy == HistoryPolicy::Never {
            return Ok(vec![]);
        }
        self.prune(now)?;
        let mut stmt = self
            .db
            .prepare("SELECT site,query,stamp FROM recent ORDER BY stamp DESC,rowid DESC")?;
        let mut rows = stmt.query([])?;
        let mut result = vec![];
        while let Some(row) = rows.next()? {
            result.push(RecentSearch {
                site: SiteId::new(&row.get::<_, String>(0)?)
                    .map_err(|_| StorageError::InvalidMetadata)?,
                tags: row
                    .get::<_, String>(1)?
                    .split(' ')
                    .map(Tag::new)
                    .collect::<std::result::Result<_, _>>()?,
                timestamp: row.get(2)?,
            });
        }
        Ok(result)
    }
    pub fn clear(&mut self) -> Result<()> {
        self.db.execute("DELETE FROM recent", [])?;
        self.session.clear();
        Ok(())
    }

    /// Explicit user action only, independent of automatic search history.
    pub fn favorite(&self, site: &SiteId, tag: &Tag, enabled: bool) -> Result<()> {
        let sql = if enabled {
            "INSERT OR IGNORE INTO favorites VALUES(?,?)"
        } else {
            "DELETE FROM favorites WHERE site=? AND tag=?"
        };
        self.db.execute(sql, (site.as_str(), tag.as_str()))?;
        Ok(())
    }
    pub fn favorites(&self, site: &SiteId) -> Result<Vec<Tag>> {
        let mut stmt = self
            .db
            .prepare("SELECT tag FROM favorites WHERE site=? ORDER BY rowid")?;
        stmt.query_map([site.as_str()], |r| r.get::<_, String>(0))?
            .map(|s| Ok(Tag::new(&s?)?))
            .collect()
    }
}

/// Copy only explicit favorite tags into a fresh database. Recent-search
/// text is never written to the backup, including unused SQLite pages.
pub(crate) fn backup_favorites(
    source: &AppPaths,
    destination: &AppPaths,
) -> std::result::Result<(), crate::MaintenanceError> {
    let Some(source) = crate::maintenance::read_database(&source.history_file())? else {
        return Ok(());
    };
    let version = source.pragma_query_value(None, "user_version", |row| row.get::<_, i32>(0))?;
    if version != 1 {
        return Err(StorageError::UnsupportedVersion(version).into());
    }
    let mut history = History::open(destination, HistoryPolicy::Never, 0)?;
    let tx = history.db.transaction()?;
    {
        let mut read = source.prepare("SELECT site, tag FROM favorites ORDER BY rowid")?;
        let mut rows = read.query([])?;
        let mut insert = tx.prepare("INSERT INTO favorites (site, tag) VALUES (?1, ?2)")?;
        while let Some(row) = rows.next()? {
            insert.execute((row.get::<_, String>(0)?, row.get::<_, String>(1)?))?;
        }
    }
    tx.commit()?;
    Ok(())
}
