use super::{
    Session,
    bookmarks::{ratings, worker},
    preferences,
};
use crate::bridge::{
    Bridge,
    dto::{self, Command, Error, Reply, Result},
    open,
};
use booru_core::PostId;
use booru_storage::{LocalMediaEntry, LocalMediaFile, MetadataStore, PreferenceSnapshot};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

const PAGE_SIZE: usize = 50;
type Candidate = (PostId, LocalMediaFile);

#[derive(Default)]
pub(super) struct Choices {
    generation: u64,
    pub(super) pending: Option<Pending>,
}

pub(super) struct Pending {
    owner: String,
    revision: u64,
    candidates: Vec<Candidate>,
    previous: Option<LocalMediaEntry>,
}

fn number(value: &str) -> Option<u64> {
    let n: u64 = value.parse().ok()?;
    (n.to_string() == value).then_some(n)
}

fn legacy_id(path: &Path) -> Option<PostId> {
    let stem = path.file_stem()?.to_str()?;
    let stem = match stem.strip_suffix(')').and_then(|s| s.rsplit_once(" (")) {
        Some((base, suffix)) if number(suffix)? > 0 => base,
        _ => stem,
    };
    let (site, digits) = match stem.strip_prefix("post-") {
        Some(name) => name.rsplit_once('-')?,
        None => (path.parent()?.file_name()?.to_str()?, stem),
    };
    Some(PostId {
        site: preferences::site_id(site).ok()?,
        number: number(digits)?,
    })
}

fn scan(
    db: &mut MetadataStore,
    root: PathBuf,
    prefs: &PreferenceSnapshot,
) -> Result<Vec<Candidate>> {
    let mut candidates = Vec::new();
    let mut dirs = vec![root];
    while let Some(dir) = dirs.pop() {
        let metadata = fs::symlink_metadata(&dir).map_err(|_| Error::InvalidFolder)?;
        if !metadata.is_dir() {
            return Err(Error::InvalidFolder);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes()
                & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
                != 0
            {
                continue;
            }
        }
        for item in fs::read_dir(dir).map_err(|_| Error::InvalidFolder)? {
            let item = item.map_err(|_| Error::InvalidFolder)?;
            let kind = item.file_type().map_err(|_| Error::InvalidFolder)?;
            let path = item.path();
            if kind.is_dir() && !item.file_name().to_string_lossy().starts_with(".partial-") {
                dirs.push(path);
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let Some(id) = legacy_id(&path) else { continue };
            let Some(post) = db.get_post(&id).map_err(|_| Error::FileFailed)? else {
                continue;
            };
            if !ratings(prefs, &id.site).allows(post.rating) {
                continue;
            }
            let Ok(file) = open::inspect_local(&path) else {
                continue;
            };
            if !db
                .local_media_registered(&file)
                .map_err(|_| Error::FileFailed)?
            {
                candidates.push((id, file));
            }
        }
    }
    candidates.sort_by(|a, b| a.1.path.cmp(&b.1.path));
    Ok(candidates)
}

fn id(value: &str) -> Result<i64> {
    value
        .parse::<i64>()
        .ok()
        .filter(|n| *n > 0 && n.to_string() == value)
        .ok_or(Error::InvalidArguments)
}

fn describe(entry: LocalMediaEntry) -> Value {
    let file = &entry.file;
    let status = match file.open_matching() {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => "missing",
        Err(err) if err.kind() == std::io::ErrorKind::InvalidData => "changed",
        Err(_) => "unavailable",
        Ok(_) => match open::local_file(file, false) {
            Ok(_) => "ready",
            Err(Error::UnsupportedImage) => "unsupported",
            Err(_) => "changed",
        },
    };
    json!({
        "id": entry.id.to_string(), "binding":file.binding_version(), "post": dto::Id::from(&entry.post.id),
        "name": file.path.file_name().unwrap_or_default().to_string_lossy(),
        "path": file.path.to_string_lossy(), "bytes": file.size.to_string(),
        "rating": dto::name(entry.post.rating), "status": status,
        "tags": dto::tags(&entry.post),
    })
}

impl Session {
    pub(super) fn clear_local_view(&mut self) {
        #[cfg(target_os = "linux")]
        self.end_local_player();
        self.previews.lock().unwrap().clear_local();
    }

    pub(super) fn discard_media(&mut self, key: &str) -> Result<Reply> {
        let (generation, _) = key.split_once('/').ok_or(Error::Stale)?;
        if generation == self.media_choices.generation.to_string() {
            self.media_choices.pending = None;
        }
        Ok(Reply::Done)
    }

    fn check_media(&self, revision: u64) -> Result<()> {
        if self.quitting || self.preferences.snapshot().revision != revision {
            return Err(Error::Stale);
        }
        Ok(())
    }

    fn take_candidates(&mut self, keys: Vec<String>, target: Option<i64>) -> Result<Pending> {
        let choices = &self.media_choices;
        let pending = choices.pending.as_ref().ok_or(Error::Stale)?;
        self.check_media(pending.revision)?;
        if pending.owner != self.scope() || target != pending.previous.as_ref().map(|e| e.id) {
            return Err(Error::Stale);
        }
        let mut indices = std::collections::BTreeSet::new();
        for key in keys {
            let (generation, index) = key.split_once('/').ok_or(Error::Stale)?;
            let index = index.parse::<usize>().map_err(|_| Error::Stale)?;
            if generation != choices.generation.to_string() || index >= pending.candidates.len() {
                return Err(Error::Stale);
            }
            indices.insert(index);
        }
        let mut pending = self.media_choices.pending.take().ok_or(Error::Stale)?;
        pending.candidates = pending
            .candidates
            .into_iter()
            .enumerate()
            .filter_map(|(i, c)| indices.contains(&i).then_some(c))
            .collect();
        Ok(pending)
    }
}

impl Bridge {
    pub(in crate::bridge) async fn remove_media(
        &self,
        client: &str,
        targets: Vec<dto::MediaTarget>,
        delete_files: bool,
        confirm: impl AsyncFnOnce(booru_storage::Language, Vec<PathBuf>) -> bool,
    ) -> Result<Reply> {
        if targets.is_empty() {
            return Err(Error::InvalidArguments);
        }
        let (paths, prefs, writer) = self.with_client(client, |s| {
            Ok((
                s.paths.clone(),
                s.preferences.snapshot(),
                s.directory_writer(),
            ))
        })?;
        let revision = prefs.revision;
        let language = prefs.preferences.language;
        let (mut db, entries, prefs) = worker(move || {
            let mut db = MetadataStore::open(&paths).map_err(|_| Error::FileFailed)?;
            let mut seen = std::collections::HashSet::new();
            let mut entries = Vec::new();
            for target in targets {
                let key = id(&target.id)?;
                if !seen.insert(key) {
                    return Err(Error::InvalidArguments);
                }
                let entry = db
                    .local_media_entry(key, |site| ratings(&prefs, site))
                    .map_err(|_| Error::FileFailed)?
                    .ok_or(Error::AccessDenied)?;
                if entry.file.binding_version() != target.binding {
                    return Err(Error::Stale);
                }
                entries.push(entry);
            }
            Ok((db, entries, prefs))
        })
        .await?;
        self.with_client(client, |s| s.check_media(revision))?;
        // Never hold the session, preference writer or a transaction over the dialog.
        if delete_files
            && !confirm(
                language,
                entries.iter().map(|e| e.file.path.clone()).collect(),
            )
            .await
        {
            return Ok(Reply::Done);
        }
        let _guard = self.library.lock().await;
        self.with_client(client, |s| {
            s.check_media(revision)?;
            s.clear_local_view();
            s.media_choices.pending = None;
            Ok(())
        })?;
        worker(move || {
            let current = writer.lock().unwrap();
            if current.snapshot().revision != revision {
                return Err(Error::Stale);
            }
            let policy = |site: &booru_core::SiteId| ratings(&prefs, site);
            let mut failed = Vec::new();
            if delete_files {
                // A filesystem operation cannot be rolled back across files. Commit
                // each successful removal separately and report every failed row.
                for entry in entries {
                    if db
                        .remove_local_media(std::slice::from_ref(&entry), policy, || {
                            open::delete_local(&entry.file).is_ok()
                        })
                        .is_err()
                    {
                        failed.push(entry.id.to_string());
                    }
                }
            } else {
                db.remove_local_media(&entries, policy, || true)
                    .map_err(|_| Error::FileFailed)?;
            }
            Ok(Reply::Library(json!({"failed":failed})))
        })
        .await
    }

    pub(in crate::bridge) fn begin_media_choice(&self, client: &str) -> Result<(u64, u64)> {
        self.with_client(client, |s| {
            s.media_choices.pending = None;
            s.media_choices.generation += 1;
            Ok((
                s.media_choices.generation,
                s.preferences.snapshot().revision,
            ))
        })
    }

    pub(in crate::bridge) async fn local_media(
        &self,
        client: &str,
        cmd: Command,
        choice: Option<((u64, u64), PathBuf)>,
    ) -> Result<Reply> {
        let _guard = self.library.lock().await;
        if matches!(cmd, Command::LocalMediaView { .. }) {
            self.with_client(client, |s| {
                #[cfg(target_os = "linux")]
                s.end_local_player();
                s.previews.lock().unwrap().clear_view();
                Ok(())
            })?;
            if matches!(cmd, Command::LocalMediaView { id: None }) {
                return Ok(Reply::Done);
            }
        }
        let (paths, prefs, writer) = self.with_client(client, |s| {
            Ok((
                s.paths.clone(),
                s.preferences.snapshot(),
                s.directory_writer(),
            ))
        })?;
        let revision = prefs.revision;
        let mut db =
            worker(move || MetadataStore::open(&paths).map_err(|_| Error::FileFailed)).await?;
        self.with_client(client, |s| s.check_media(revision))?;
        let reply = match cmd {
            Command::LocalMediaList { query, before } => {
                let before = before.as_deref().map(id).transpose()?;
                worker(move || {
                    let mut entries = db.local_media_page(&query, before, PAGE_SIZE + 1, |site| ratings(&prefs, site))
                        .map_err(|_| Error::FileFailed)?;
                    let more = entries.len() > PAGE_SIZE;
                    entries.truncate(PAGE_SIZE);
                    Ok(Reply::Library(json!({"entries": entries.into_iter().map(describe).collect::<Vec<_>>(), "more":more})))
                }).await?
            }
            Command::LocalMediaPreview { id: key, binding } => {
                let grant = worker(move || {
                    let entry = db
                        .local_media_entry(id(&key)?, |site| ratings(&prefs, site))
                        .map_err(|_| Error::FileFailed)?
                        .ok_or(Error::AccessDenied)?;
                    if binding != entry.file.binding_version() {
                        return Err(Error::Stale);
                    }
                    open::local_file(&entry.file, false)?;
                    crate::bridge::local_stream::Grant::new(entry.file)
                })
                .await?;
                self.with_client(client, |s| {
                    s.check_media(revision)?;
                    let (key, uri, video) = s.previews.lock().unwrap().local_tile(grant)?;
                    Ok(Reply::Library(json!({"key":key,"uri":uri,"video":video, "poster":video && cfg!(target_os="linux")})))
                })?
            }
            Command::LocalMediaView { id: Some(key) } => {
                let file = worker(move || {
                    let entry = db
                        .local_media_entry(id(&key)?, |site| ratings(&prefs, site))
                        .map_err(|_| Error::FileFailed)?
                        .ok_or(Error::AccessDenied)?;
                    open::local_file(&entry.file, false)?;
                    crate::bridge::local_stream::Grant::new(entry.file)
                })
                .await?;
                self.with_client(client, |s| {
                    s.check_media(revision)?;
                    let (uri, video) = s.previews.lock().unwrap().local_view(file);
                    Ok(Reply::Library(json!({"uri":uri,"video":video})))
                })?
            }
            Command::LocalMediaOpen { id: key } => {
                let file = worker(move || {
                    let entry = db
                        .local_media_entry(id(&key)?, |site| ratings(&prefs, site))
                        .map_err(|_| Error::FileFailed)?
                        .ok_or(Error::AccessDenied)?;
                    Ok(entry.file)
                })
                .await?;
                self.with_client(client, |s| s.check_media(revision))?;
                worker(move || {
                    let prefs = writer.lock().unwrap();
                    if prefs.snapshot().revision != revision {
                        return Err(Error::Stale);
                    }
                    open::local_file(&file, true)
                })
                .await?
            }
            Command::LocalMediaAddDownload { job_id } => {
                let (job, post, saved) = self.with_client(client, |s| {
                    let job = s.job(&job_id)?;
                    let (post, saved) = s
                        .facade
                        .library_candidate(job)
                        .ok_or(Error::InvalidJobState)?;
                    if !ratings(&prefs, &post.id.site).allows(post.rating) {
                        return Err(Error::AccessDenied);
                    }
                    Ok((job, post, saved))
                })?;
                worker(move || {
                    let file = LocalMediaFile::from_saved(&saved).ok_or(Error::FileChanged)?;
                    open::local_file(&file, false)?;
                    let prefs = writer.lock().unwrap();
                    if prefs.snapshot().revision != revision {
                        return Err(Error::Stale);
                    }
                    db.record_local_media(&post, &saved)
                        .map_err(|_| Error::FileFailed)
                })
                .await?;
                self.with_client(client, |s| {
                    s.facade.mark_in_library(job);
                    Ok(Reply::Done)
                })?
            }
            Command::LocalMediaScan | Command::LocalMediaRelink { key: None, .. } => {
                let ((generation, started), path) = choice.ok_or(Error::AccessDenied)?;
                if started != revision {
                    return Err(Error::Stale);
                }
                let (candidates, previous) = worker(move || {
                    if let Command::LocalMediaRelink { id: key, .. } = cmd {
                        let entry = db
                            .local_media_entry(id(&key)?, |site| ratings(&prefs, site))
                            .map_err(|_| Error::FileFailed)?
                            .ok_or(Error::AccessDenied)?;
                        Ok((
                            vec![(entry.post.id.clone(), open::inspect_local(&path)?)],
                            Some(entry),
                        ))
                    } else {
                        Ok((scan(&mut db, path, &prefs)?, None))
                    }
                })
                .await?;
                self.with_client(client, |s| {
                    s.check_media(revision)?;
                    if generation != s.media_choices.generation { return Err(Error::Stale); }
                    let list = candidates.iter().enumerate().map(|(i,(post,file))| json!({
                        "key":format!("{generation}/{i}"), "post":dto::Id::from(post), "path":file.path.to_string_lossy()
                    })).collect::<Vec<_>>();
                    s.media_choices.pending = Some(Pending {owner:client.to_owned(),revision,candidates,previous});
                    Ok(Reply::Library(json!({"candidates":list})))
                })?
            }
            Command::LocalMediaImport { .. } | Command::LocalMediaRelink { key: Some(_), .. } => {
                let (keys, target) = match cmd {
                    Command::LocalMediaImport { keys } => (keys, None),
                    Command::LocalMediaRelink {
                        id: entry,
                        key: Some(key),
                    } => (vec![key], Some(id(&entry)?)),
                    _ => unreachable!(),
                };
                let pending = self.with_client(client, |s| s.take_candidates(keys, target))?;
                worker(move || {
                    let current = writer.lock().unwrap();
                    if current.snapshot().revision != revision {
                        return Err(Error::Stale);
                    }
                    let policy = |site: &booru_core::SiteId| ratings(&prefs, site);
                    for (_, file) in &pending.candidates {
                        open::local_file(file, false)?;
                    }
                    if let Some(entry) = pending.previous {
                        let (_, file) = pending.candidates.first().ok_or(Error::Stale)?;
                        db.relink_local_media(&entry, file, policy)
                            .map_err(|_| Error::FileFailed)?;
                    } else {
                        db.import_local_media(&pending.candidates, policy)
                            .map_err(|_| Error::FileFailed)?;
                    }
                    Ok(Reply::Done)
                })
                .await?
            }
            _ => return Err(Error::AccessDenied),
        };
        self.with_client(client, |s| s.check_media(revision))?;
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_names_require_site_and_canonical_number() {
        for name in [
            "медиа/yande.re/18446744073709551615 (3).png",
            "post-yande.re-18446744073709551615.jpg",
        ] {
            let post = legacy_id(Path::new(name)).unwrap();
            assert_eq!(post.site.as_str(), "yande.re");
            assert_eq!(post.number, u64::MAX);
        }
        for name in [
            "other/42.png",
            "42.png",
            "danbooru/42 (0).jpg",
            "post-other-1.jpg",
            "post-gelbooru-01.png",
        ] {
            assert!(legacy_id(Path::new(name)).is_none());
        }
    }
}
