use super::{super::Bridge, *};
use booru_core::{BookmarkFolderId as Folder, BookmarkRule, Post, SiteId};
use booru_storage::{BookmarkView as View, MetadataStore as Store, PreferenceSnapshot};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::bridge) enum Edit {
    Create {
        parent: Option<String>,
        name: String,
    },
    Rename {
        id: String,
        name: String,
    },
    MoveFolder {
        id: String,
        parent: Option<String>,
        index: usize,
    },
    DeleteFolder {
        id: String,
    },
    AutoAdd {
        id: String,
        enabled: bool,
    },
    Rule {
        id: String,
        site: Option<String>,
        tag: String,
        enabled: bool,
    },
    Cover {
        id: String,
        key: Option<String>,
    },
    Delete {
        key: String,
    },
    Move {
        key: String,
        from: String,
        to: Option<String>,
    },
    Order {
        key: String,
        view: String,
        target: String,
    },
}

impl From<booru_storage::BookmarkError> for Error {
    fn from(e: booru_storage::BookmarkError) -> Self {
        use booru_storage::BookmarkError::*;
        match e {
            Missing | Revoked => Error::Stale,
            Cycle | InvalidData | InvalidThumbnail | Version(_) | Json(_) => {
                Error::InvalidArguments
            }
            _ => Error::FileFailed,
        }
    }
}
fn folder(s: &str) -> Result<Folder> {
    Folder::parse(s).map_err(|_| Error::InvalidArguments)
}
fn optional(s: Option<String>) -> Result<Option<Folder>> {
    s.as_deref().map(folder).transpose()
}
fn view(s: &str) -> Result<View> {
    Ok(match s {
        "all" => View::All,
        "unsorted" => View::Unsorted,
        _ => View::Folder(folder(s)?),
    })
}
fn post_key(id: &PostId) -> String {
    format!("{}:{}", id.site, id.number)
}
fn post_id(s: &str) -> Result<PostId> {
    let (site, n) = s.split_once(':').ok_or(Error::InvalidArguments)?;
    Ok(PostId {
        site: preferences::site_id(site)?,
        number: n.parse().map_err(|_| Error::InvalidArguments)?,
    })
}
fn ratings(p: &PreferenceSnapshot, site: &SiteId) -> RatingSelection {
    if preferences::site_id(site.as_str()).is_err() {
        return RatingSelection::Explicit(Default::default());
    }
    p.ratings(site, supported(site.as_str()))
}

fn edit(db: &mut Store, p: &PreferenceSnapshot, action: Edit) -> Result<()> {
    let allowed = |s: &str| -> Result<PostId> {
        let id = post_id(s)?;
        if !db.bookmark_allowed(&id, |site| ratings(p, site))? {
            return Err(Error::UnknownSelection);
        }
        Ok(id)
    };
    match action {
        Edit::Create { parent, name } => {
            db.create_bookmark_folder(optional(parent)?, &name)?;
        }
        Edit::Rename { id, name } => db.rename_bookmark_folder(folder(&id)?, &name)?,
        Edit::MoveFolder { id, parent, index } => {
            db.move_bookmark_folder(folder(&id)?, optional(parent)?, index)?
        }
        Edit::DeleteFolder { id } => db.delete_bookmark_folder(folder(&id)?)?,
        Edit::AutoAdd { id, enabled } => db.set_bookmark_auto_add(folder(&id)?, enabled)?,
        Edit::Rule {
            id,
            site,
            tag,
            enabled,
        } => db.set_bookmark_rule(
            &BookmarkRule {
                folder: folder(&id)?,
                site: site.as_deref().map(preferences::site_id).transpose()?,
                tag: Tag::new(&tag).map_err(|_| Error::InvalidArguments)?,
            },
            enabled,
        )?,
        Edit::Cover { id, key } => db.set_bookmark_cover(
            folder(&id)?,
            key.as_deref().map(allowed).transpose()?.as_ref(),
        )?,
        Edit::Delete { key } => db.delete_bookmark(&allowed(&key)?)?,
        Edit::Move { key, from, to } => {
            let id = allowed(&key)?;
            let to = optional(to)?;
            match view(&from)? {
                View::All => db.add_bookmark_member(&id, to.ok_or(Error::InvalidArguments)?)?,
                View::Folder(f) => db.move_bookmark(&id, Some(f), to, usize::MAX)?,
                View::Unsorted => db.move_bookmark(&id, None, to, usize::MAX)?,
            }
        }
        Edit::Order {
            key,
            view: v,
            target,
        } => db.place_relative(&allowed(&key)?, view(&v)?, &allowed(&target)?)?,
    }
    Ok(())
}

fn tree(db: &Store, p: &PreferenceSnapshot) -> Result<Value> {
    let (all, unsorted, counts) = db.bookmark_counts(|s| ratings(p, s))?;
    let folders=db.bookmark_folders()?.into_iter().map(|f|json!({"id":f.id.to_string(),"parent":f.parent.map(|id|id.to_string()),"name":f.name,"count":counts.get(&f.id).copied().unwrap_or(0)})).collect::<Vec<_>>();
    let rules=db.bookmark_rules()?.into_iter().map(|r|json!({"id":r.folder.to_string(),"tag":r.tag.as_str(),"site":r.site.map(|s|s.to_string())})).collect::<Vec<_>>();
    let automatic = db
        .bookmark_auto_add_folders()?
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    Ok(json!({"all":all,"unsorted":unsorted,"folders":folders,"rules":rules,"automatic":automatic}))
}
fn list(
    db: &Store,
    p: &PreferenceSnapshot,
    v: &str,
    query: &str,
    recent: bool,
    offset: usize,
) -> Result<Value> {
    let (posts, total) =
        db.bookmark_page(view(v)?, |s| ratings(p, s), recent, query, offset, 200)?;
    let rows = posts
        .into_iter()
        .map(|post| {
            let tags = post.tags.iter().map(|t| t.as_str()).collect::<Vec<_>>();
            json!({"key":post_key(&post.id),"rating":dto::name(post.rating),"tags":tags})
        })
        .collect::<Vec<_>>();
    let mut body = tree(db, p)?;
    body["posts"] = json!(rows);
    body["total"] = json!(total);
    Ok(body)
}
fn prepare(db: &Store, p: &PreferenceSnapshot, post: &Post) -> Result<Value> {
    let mut body = tree(db, p)?;
    body["members"] = json!(
        db.bookmark_memberships(&post.id)?
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    );
    body["suggested"] = json!(
        booru_core::suggested_bookmark_folders(post, &db.bookmark_rules()?)
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    );
    Ok(body)
}
impl Session {
    fn book_revision(&self) -> String {
        format!(
            "{}:{}",
            self.library_revision,
            self.preferences.snapshot().revision
        )
    }
    // Only the final COMMIT competes with revocation. No session lock
    // is held by the writer while SQLite waits for locks or writes data.
    fn begin_bookmark_commit(&mut self) -> Arc<Mutex<bool>> {
        self.invalidate_library();
        let permit = Arc::new(Mutex::new(true));
        self.bookmark_commit = Some(permit.clone());
        permit
    }

    pub(in crate::bridge) fn revoke_bookmark_commit(&mut self) {
        if let Some(permit) = self.bookmark_commit.take() {
            *permit.lock().unwrap() = false;
        }
    }

    pub(super) fn invalidate_library(&mut self) {
        self.revoke_bookmark_commit();
        self.library_revision += 1;
        self.previews.lock().unwrap().clear_library();
    }
    fn original(&self, key: &str) -> Result<()> {
        let prefs = self.preferences.snapshot();
        let mut options = self.options(&prefs.preferences.downloads, None)?;
        options.quality = booru_core::DownloadQuality::Original;
        self.facade.session_enqueue_planned(
            self.id()?,
            self.downloadable(key)?,
            options,
            Arc::new(booru_storage::local_download_date),
        )?;
        Ok(())
    }
}

async fn worker<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|_| Error::Unavailable)?
}

impl Bridge {
    pub(in crate::bridge) async fn bookmarks(
        &self,
        client: &str,
        cmd: Command,
        path: Option<PathBuf>,
    ) -> Result<Reply> {
        // Serialize library writes and viewport publication without holding the session
        // mutex over a cache read, SQLite transaction or file dialog.
        let _guard = self.library.lock().await;
        if matches!(cmd, Command::BookmarkRelease) {
            return self.with_client(client, |s| {
                s.invalidate_library();
                Ok(Reply::Done)
            });
        }
        let (paths, p, rev) = self.with_client(client, |s| {
            Ok((s.paths.clone(), s.preferences.snapshot(), s.book_revision()))
        })?;
        let check = |s: &Session| {
            if s.book_revision() == rev && !s.quitting {
                Ok(())
            } else {
                Err(Error::Stale)
            }
        };
        let mut db = worker(move || Store::open(&paths).map_err(|_| Error::FileFailed)).await?;
        self.with_client(client, |s| check(s))?;
        let export = matches!(cmd, Command::BookmarkExport { .. });
        let mut body = match cmd {
            Command::BookmarkPrepare { selection } => {
                let post =
                    self.with_client(client, |s| Ok(s.downloadable(&selection)?.post().clone()))?;
                let result = worker(move || prepare(&db, &p, &post)).await?;
                self.with_client(client, |s| s.validate_download(&selection))?;
                result
            }
            Command::BookmarkSave {
                revision,
                selection,
                folders,
                drafts,
            } if revision == rev => {
                let ids = folders
                    .iter()
                    .map(|s| folder(s))
                    .collect::<Result<Vec<_>>>()?;
                let preview = self.with_client(client, |s| {
                    s.facade
                        .session_bookmark_preview(s.id()?, s.downloadable(&selection)?)
                        .map_err(|_| Error::Stale)
                })?;
                let bytes = preview.await.unwrap_or_default();
                let (post, permit, preferences) = self.with_client(client, |s| {
                    check(s)?;
                    let selected = s.downloadable(&selection)?;
                    let post = s
                        .facade
                        .session_bookmark_post(s.id()?, selected)
                        .map_err(|_| Error::Stale)?;
                    Ok((post, s.begin_bookmark_commit(), s.directory_writer()))
                })?;
                let added = worker(move || {
                    Ok(
                        db.save_bookmark_checked(&post, &ids, &drafts, bytes.as_deref(), || {
                            let guard = permit.lock().unwrap();
                            let prefs = preferences.try_lock().ok()?;
                            (*guard && prefs.snapshot().revision == p.revision)
                                .then_some((guard, prefs))
                        })?,
                    )
                })
                .await?;
                let failed = added
                    && p.preferences.bookmark_original
                    && self
                        .with_client(client, |s| s.original(&selection))
                        .is_err();
                return Ok(Reply::Library(
                    json!({"added":added,"download_failed":failed}),
                ));
            }
            Command::BookmarkList {
                view,
                query,
                recent,
                offset,
            } => worker(move || list(&db, &p, &view, &query, recent, offset)).await?,
            Command::BookmarkKeys {
                revision,
                view: scope,
                query,
            } if revision == rev => {
                let scope = view(&scope)?;
                worker(move || {
                    let keys = db
                        .bookmark_keys(scope, |s| ratings(&p, s), &query)?
                        .iter()
                        .map(post_key)
                        .collect::<Vec<_>>();
                    Ok(json!({ "keys": keys }))
                })
                .await?
            }
            Command::BookmarkRemove {
                revision,
                view: scope,
                query,
                keys,
                from_folder,
            } if revision == rev => {
                let scope = view(&scope)?;
                let keys = keys
                    .iter()
                    .map(|key| post_id(key))
                    .collect::<Result<Vec<_>>>()?;
                let (permit, preferences) = self.with_client(client, |s| {
                    check(s)?;
                    Ok((s.begin_bookmark_commit(), s.directory_writer()))
                })?;
                worker(move || {
                    db.remove_bookmarks_checked(
                        scope,
                        |site| ratings(&p, site),
                        &query,
                        &keys,
                        from_folder,
                        || {
                            let guard = permit.lock().unwrap();
                            let prefs = preferences.try_lock().ok()?;
                            (*guard && prefs.snapshot().revision == p.revision)
                                .then_some((guard, prefs))
                        },
                    )?;
                    Ok(())
                })
                .await?;
                return Ok(Reply::Done);
            }
            Command::BookmarkVisible { revision, keys } if revision == rev => {
                if keys.len() > MAX_VISIBLE {
                    return Err(Error::PreviewCapacity);
                }
                let images = worker(move || {
                    let mut budget = 16 * 1024 * 1024;
                    keys.into_iter()
                        .map(|key| {
                            let policy = |site: &SiteId| ratings(&p, site);
                            let image = if let Some(id) = key.strip_prefix("cover:") {
                                db.bookmark_cover(folder(id)?, policy)
                            } else {
                                db.bookmark_thumbnail(&post_id(&key)?, policy)
                            };
                            let data = image
                                .unwrap_or_default()
                                .map(|x| x.bytes)
                                .filter(|bytes| bytes.len() <= budget);
                            budget -= data.as_ref().map_or(0, Vec::len);
                            Ok((key, data))
                        })
                        .collect::<Result<Vec<_>>>()
                })
                .await?;
                return self.with_client(client, |s| {
                    check(s)?;
                    let images = s.previews.lock().unwrap().library(images);
                    Ok(Reply::Library(json!({"images":images})))
                });
            }
            Command::BookmarkEdit {
                revision,
                edit: action,
            } if revision == rev => {
                self.with_client(client, |s| {
                    check(s)?;
                    s.invalidate_library();
                    Ok(())
                })?;
                worker(move || edit(&mut db, &p, action)).await?;
                return Ok(Reply::Done);
            }
            Command::BookmarkImport { revision } | Command::BookmarkExport { revision }
                if revision == rev =>
            {
                let Some(file) = path else {
                    return Ok(Reply::Done);
                };
                self.with_client(client, |s| check(s))?;
                worker(move || {
                    if export {
                        db.export_bookmarks(&file)?
                    } else {
                        db.import_bookmarks(&file)?
                    };
                    Ok(())
                })
                .await?;
                // Imports are additive. Existing thumbnails remain authorized
                // until commit, and a rejected document leaves no state change.
                if !export {
                    let mut session = self.session.get().ok_or(Error::Stale)?.lock().unwrap();
                    session.as_mut().ok_or(Error::Stale)?.invalidate_library();
                }
                return Ok(Reply::Done);
            }
            _ => return Err(Error::Stale),
        };
        self.with_client(client, |s| check(s))?;
        body["revision"] = json!(rev);
        Ok(Reply::Library(body))
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn resetting_the_feed_revokes_an_in_progress_confirmation() {
        let mut s = super::super::super::offline::start(Default::default()).unwrap();
        let commit = s.begin_bookmark_commit();
        assert!(*commit.lock().unwrap());
        s.reset();
        assert!(!*commit.lock().unwrap());
        let next = s.begin_bookmark_commit();
        s.invalidate_library();
        assert!(!*next.lock().unwrap());
    }
}
