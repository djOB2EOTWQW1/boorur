use super::super::{
    Bridge,
    dto::{Error, Reply, Result},
    open, pick_folder,
};
use booru_storage::{
    AppPaths, CacheSettings, CacheStore, DataClass, DiskThumbnailCache, Maintenance,
    PreferenceStore,
};
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;
use tauri::{Manager, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::bridge) enum Action {
    Inventory {},
    Favorites {
        site: String,
    },
    RemoveFavorite {
        site: String,
        tag: String,
    },
    Logs {},
    ClearLogs {},
    Diagnostics {},
    ExportReport {
        token: String,
    },
    ExportSettings {},
    Version {},
    OpenFolder {
        class: Class,
    },
    ClearCache {},
    ClearNamed {},
    ClearThumbnails {},
    Expire {},
    Compact {},
    Policy {
        revision: String,
        cache: CacheSettings,
    },
    Backup {},
    Restore {},
    Move {
        class: Class,
    },
    Github {},
    Issue {},
}

impl Action {
    fn about_page(&self) -> Option<open::Page> {
        match self {
            Self::Github {} => Some(open::Page::Github),
            Self::Issue {} => Some(open::Page::Issue),
            _ => None,
        }
    }
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub(in crate::bridge) enum Class {
    Metadata,
    Downloads,
    Cache,
    Settings,
    Images,
}
impl Class {
    fn directory(self, paths: &AppPaths, images: Option<PathBuf>) -> Result<PathBuf> {
        Ok(match self {
            Self::Metadata => paths.data_dir().to_owned(),
            Self::Settings => paths.config_dir().to_owned(),
            Self::Cache => paths.cache_dir().to_owned(),
            Self::Downloads => paths.downloads_dir(),
            Self::Images => images.ok_or(Error::InvalidFolder)?,
        })
    }

    fn movable(self) -> Result<DataClass> {
        match self {
            Self::Metadata => Ok(DataClass::Metadata),
            Self::Downloads => Ok(DataClass::Downloads),
            Self::Cache => Ok(DataClass::CacheDatabase),
            _ => Err(Error::InvalidArguments),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::Path};

    #[test]
    fn about_actions_resolve_fixed_https_targets() {
        for (kind, expected) in [
            ("github", "https://github.com/djOB2EOTWQW1/boorur"),
            ("issue", "https://github.com/djOB2EOTWQW1/boorur/issues/new"),
        ] {
            let action: Action = serde_json::from_value(json!({"kind":kind})).unwrap();
            let record = |page: open::Page| assert_eq!(page.url(), expected);
            record(action.about_page().unwrap());
            assert!(
                serde_json::from_value::<Action>(
                    json!({"kind":kind,"url":"https://example.invalid/"})
                )
                .is_err()
            );
        }
    }

    #[test]
    fn open_folder_classes_pass_existing_directories_and_report_failures() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let paths = AppPaths::new(root.join("settings"), root.join("data"), root.join("cache"));
        let images = root.join("Мои изображения");
        for (class, expected) in [
            ("metadata", root.join("data")),
            ("settings", root.join("settings")),
            ("cache", root.join("cache")),
            ("downloads", root.join("data/downloads")),
            ("images", images.clone()),
        ] {
            fs::create_dir_all(&expected).unwrap();
            let action: Action =
                serde_json::from_value(json!({"kind":"open_folder","class":class})).unwrap();
            let Action::OpenFolder { class } = action else {
                panic!("expected a folder action")
            };
            let path = class.directory(&paths, Some(images.clone())).unwrap();
            assert!(matches!(
                open::folder_with(&path, |target| {
                    assert_eq!(target, expected);
                    Ok(Reply::Done)
                }),
                Ok(Reply::Done)
            ));
        }
        assert!(matches!(
            Class::Images.directory(&paths, None),
            Err(Error::InvalidFolder)
        ));
        assert!(matches!(
            open::folder_with(&images, |_| Err(Error::OpenFailed)),
            Err(Error::OpenFailed)
        ));
        fs::remove_dir(&images).unwrap();
        let rejected = |_: &Path| panic!("an invalid folder reached the launcher");
        assert!(matches!(
            open::folder_with(&images, rejected),
            Err(Error::InvalidFolder)
        ));
        fs::write(&images, b"not a directory").unwrap();
        assert!(matches!(
            open::folder_with(&images, rejected),
            Err(Error::InvalidFolder)
        ));
        assert!(matches!(
            open::folder_with(Path::new("."), rejected),
            Err(Error::InvalidFolder)
        ));
        assert!(
            serde_json::from_value::<Action>(
                json!({"kind":"open_folder","class":"images","path":images})
            )
            .is_err()
        );
    }
}
pub(in crate::bridge) fn cache(paths: &AppPaths) -> Result<(DiskThumbnailCache, PreferenceStore)> {
    let preferences = PreferenceStore::open(paths).map_err(|_| Error::Unavailable)?;
    let policy = preferences.snapshot().preferences.cache.policy();
    let cache = CacheStore::open(paths, policy).map_err(|_| Error::Unavailable)?;
    Ok((DiskThumbnailCache::new(cache), preferences))
}
impl super::Session {
    pub(in crate::bridge) fn maintenance_ready(&self) -> Result<()> {
        #[cfg(any(test, feature = "bridge-offline"))]
        if self.offline_root.is_some() {
            return Err(Error::Unavailable);
        }
        if self.jobs.borrow().iter().any(|j| j.state.active()) {
            return Err(Error::PostActive);
        }
        Ok(())
    }
    pub(in crate::bridge) fn portable_settings(&self) -> Result<String> {
        portable(&self.preferences.snapshot())
    }
}
fn exclusive(
    defaults: AppPaths,
    action: Action,
    destination: PathBuf,
    source: Option<PathBuf>,
) -> Result<()> {
    // Retired thumbnail workers may still own the shared lease.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    let mut maintenance = loop {
        match Maintenance::open(&defaults) {
            Ok(m) => break m,
            Err(booru_storage::MaintenanceError::Busy) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(40))
            }
            Err(_) => return Err(Error::Unavailable),
        }
    };
    match action {
        Action::Backup {} => maintenance.backup(&destination),
        Action::Restore {} => {
            booru_storage::restore_profile(&source.ok_or(Error::InvalidFolder)?, &destination)
                .map(|_| ())
        }
        Action::Move { class } => maintenance.relocate(class.movable()?, &destination),
        _ => return Err(Error::InvalidArguments),
    }
    .map_err(|_| Error::FileFailed)
}
async fn restart(
    window: WebviewWindow,
    state: &Bridge,
    client: &str,
    action: Action,
) -> Result<Reply> {
    let language = state.with_settings(client, |s| {
        s.maintenance_ready()?;
        Ok(s.preferences.snapshot().preferences.language)
    })?;
    if let Action::Move { class } = action {
        class.movable()?;
    }
    let source = if matches!(action, Action::Restore {}) {
        let Some(src) = pick_folder(&window).await? else {
            return Ok(Reply::Done);
        };
        Some(src)
    } else {
        None
    };
    let Some(parent) = pick_folder(&window).await? else {
        return Ok(Reply::Done);
    };
    let destination = parent.join(match action {
        Action::Backup {} => "boorur-backup",
        Action::Restore {} => "boorur-restored",
        Action::Move {
            class: Class::Cache,
        } => "boorur-cache",
        Action::Move {
            class: Class::Downloads,
        } => "boorur-downloads",
        _ => "boorur-data",
    });
    if destination.try_exists().unwrap_or(true) {
        return Err(Error::InvalidFolder);
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    let path = destination.display();
    use booru_storage::Language;
    use tauri_plugin_dialog::MessageDialogButtons;
    let (prompt, buttons) = match language {
        Language::English => (
            format!(
                "Restart boorur and write to {path}? Existing data will be kept. Private tabs and queue history will close."
            ),
            MessageDialogButtons::OkCancel,
        ),
        Language::Russian => (
            format!(
                "Перезапустить boorur и записать данные в {path}? Существующие данные сохранятся. Приватные вкладки и история очереди закроются."
            ),
            MessageDialogButtons::OkCancelCustom("Продолжить".into(), "Отмена".into()),
        ),
    };
    window
        .dialog()
        .message(prompt)
        .buttons(buttons)
        .show(move |ok| {
            let _ = tx.send(ok);
        });
    if !rx.await.unwrap_or(false) {
        return Ok(Reply::Done);
    }
    let defaults = {
        let mut guard = state.session.get().ok_or(Error::Stale)?.lock().unwrap();
        let s = guard.as_mut().ok_or(Error::Stale)?;
        s.check_settings(client)?;
        s.maintenance_ready()?;
        #[cfg(feature = "bridge-offline")]
        let defaults = {
            let dir = s.paths.config_dir().parent().ok_or(Error::Unavailable)?;
            AppPaths::new(dir.join("config"), dir.join("data"), dir.join("cache"))
        };
        #[cfg(not(feature = "bridge-offline"))]
        let defaults = AppPaths::discover().map_err(|_| Error::Unavailable)?;
        if s.prevent_close() {
            return Err(Error::FileFailed);
        }
        drop(guard.take());
        defaults
    };
    crate::diagnostics::note(crate::diagnostics::Activity::Maintenance);
    let ok = tokio::task::spawn_blocking(move || exclusive(defaults, action, destination, source))
        .await
        .is_ok_and(|r| r.is_ok());
    if !ok {
        crate::diagnostics::note(crate::diagnostics::Activity::Failure);
    }
    let app = window.app_handle().clone();
    let message = match (language, ok) {
        (Language::English, true) => "Operation complete. Restarting boorur.",
        (Language::English, false) => {
            "Operation failed. Close other clients and check the destination. Restarting with the existing profile."
        }
        (Language::Russian, true) => "Операция завершена. boorur перезапускается.",
        (Language::Russian, false) => {
            "Операция не удалась. Закройте другие экземпляры приложения и проверьте папку назначения. boorur перезапускается с текущим профилем."
        }
    };
    window
        .dialog()
        .message(message)
        .show(move |_| app.request_restart());
    Ok(Reply::Done)
}
pub(in crate::bridge) async fn run(
    window: WebviewWindow,
    state: &Bridge,
    client: &str,
    action: Action,
) -> Result<Reply> {
    use super::super::diagnostics;
    state.with_settings(client, |_| {
        let caps = super::super::capabilities::Capabilities::current();
        match action {
            Action::OpenFolder { .. } => caps.open_folder.require(),
            _ if action.about_page().is_some() => caps.open_link.require(),
            _ => Ok(()),
        }
    })?;
    match action {
        Action::Logs {} | Action::ClearLogs {} => {
            return Ok(diagnostics::logs(matches!(action, Action::ClearLogs {})));
        }
        Action::Version {} => {
            return Ok(Reply::Service(json!({"version":env!("CARGO_PKG_VERSION")})));
        }
        Action::ExportReport { token } => {
            let text = state.with_settings(client, |s| {
                s.report
                    .as_ref()
                    .filter(|(owner, key, _)| owner == client && key == &token)
                    .map(|(_, _, text)| text.clone())
                    .ok_or(Error::Stale)
            })?;
            return diagnostics::save(
                &window,
                state,
                client,
                text.to_string(),
                "boorur-diagnostics.json",
            )
            .await;
        }
        Action::ExportSettings {} => {
            let text = state.with_settings(client, |s| s.portable_settings())?;
            return diagnostics::save(&window, state, client, text, "boorur-settings.json").await;
        }
        _ => {}
    }
    let (paths, cache, snapshot, images) = state.with_settings(client, |s| {
        let snapshot = s.preferences.snapshot();
        let images = s
            .options(&snapshot.preferences.downloads, None)
            .ok()
            .map(|o| o.root.directory());
        Ok((s.paths.clone(), s.cache.clone(), snapshot, images))
    })?;
    if matches!(
        action,
        Action::Backup {} | Action::Restore {} | Action::Move { .. }
    ) {
        drop((paths, cache));
        return restart(window, state, client, action).await;
    }
    let app = window.app_handle().clone();
    let client = client.to_owned();
    tokio::task::spawn_blocking(move || -> Result<Reply> {
        let state = app.state::<Bridge>();
        state.with_settings(&client, |_| Ok(()))?;
        if let Some(page) = action.about_page() {
            return open::page(page);
        }
        match action {
            Action::Favorites { site } => state.with_settings(&client, |s| {
                let site = super::preferences::site_id(&site)?;
                let tags = s
                    .tag_store()?
                    .favorites(&site)
                    .map_err(|_| Error::Unavailable)?;
                Ok(Reply::Service(
                    json!({"tags":tags.iter().map(|t|t.as_str()).collect::<Vec<_>>()}),
                ))
            }),
            Action::RemoveFavorite { site, tag } => state.with_settings(&client, |s| {
                let site = super::preferences::site_id(&site)?;
                let tag = booru_core::Tag::new(&tag).map_err(|_| Error::InvalidArguments)?;
                s.tag_store()?
                    .favorite(&site, &tag, false)
                    .map_err(|_| Error::Unavailable)?;
                Ok(Reply::Done)
            }),
            Action::Diagnostics {} => {
                let size = std::fs::metadata(paths.cache_file()).ok().map(|m| m.len());
                let text = crate::diagnostics::report(size);
                let token = getrandom::u64()
                    .map_err(|_| Error::Unavailable)?
                    .to_string();
                state.with_settings(&client, |s| {
                    s.report = Some((client.clone(), token.clone(), text.as_str().into()));
                    Ok(())
                })?;
                Ok(Reply::Service(json!({"text":text,"token":token})))
            }
            Action::Inventory {} => {
                let rows = booru_storage::inventory(&paths)
                    .map_err(|_| Error::Unavailable)?
                    .into_iter()
                    .map(|r| {
                        json!({
                        "class":format!("{:?}",r.class),
                        "path":r.path.map(|p|p.display().to_string()),
                        "bytes":r.file_bytes.or(r.payload_bytes).map(|n|n.to_string())
                        })
                    })
                    .collect::<Vec<_>>();
                Ok(Reply::Service(json!({
                "rows":rows,"cache":snapshot.preferences.cache,
                "revision":snapshot.revision.to_string(),
                "images":images.map(|p|p.display().to_string())
                })))
            }
            Action::OpenFolder { class } => open::folder(&class.directory(&paths, images)?),
            _ => cache.maintain(|store| {
                match action {
                    Action::Policy { revision, cache } => {
                        state.with_settings(&client, |s| {
                            if revision != snapshot.revision.to_string() {
                                return Err(Error::Stale);
                            }
                            s.preferences
                                .apply(snapshot.revision, |p| p.cache = cache)
                                .map_err(|_| Error::Unavailable)?;
                            s.broadcast_preferences();
                            Ok(())
                        })?;
                        let p = cache.policy();
                        return store
                            .apply_persisted_policy(p)
                            .map(|_| Reply::Done)
                            .map_err(|_| Error::CleanupFailed);
                    }
                    Action::ClearThumbnails {} => store.clear_thumbnails(),
                    Action::ClearNamed {} => store.clear_all_named(),
                    Action::ClearCache {} => store.clear(),
                    Action::Expire {} => store.expire(),
                    Action::Compact {} => store.compact().map(|_| 0),
                    _ => return Err(Error::InvalidArguments),
                }
                .map_err(|_| Error::FileFailed)?;
                Ok(Reply::Done)
            }),
        }
    })
    .await
    .map_err(|_| Error::Unavailable)?
}

fn portable(snapshot: &booru_storage::PreferenceSnapshot) -> Result<String> {
    let p = &snapshot.preferences;
    let mut data: serde_json::Value =
        serde_json::from_slice(&snapshot.export().map_err(|_| Error::Unavailable)?)
            .map_err(|_| Error::Unavailable)?;
    data["version"] = json!(2);
    data["suggestions"] = json!(p.suggestions);
    data["download_quality"] = json!(super::dto::quality(p.downloads.quality()));
    data["personalization"] = json!(p.personalization);
    data["interface_scale"] = json!(p.interface_scale);
    data["color_transitions"] = json!(p.color_transitions);
    data["cache"] = json!(p.cache);
    data["viewer"] = json!(p.viewer);
    data["playback"] = json!(p.playback);
    data["bookmark_original"] = json!(p.bookmark_original);
    data["unload_minutes"] = json!(p.unload_minutes);
    data["unload_memory_bytes"] = json!(p.unload_memory_bytes);
    data["reset_search"] = json!(p.reset_search);
    data["reset_restart"] = json!(p.reset_restart);
    data["reset_site"] = json!(p.reset_site);
    data["download_folders"] = json!(p.downloads.folders());
    data["download_filename"] = json!(p.downloads.filename());
    serde_json::to_string_pretty(&data).map_err(|_| Error::Unavailable)
}
#[test]
fn wait_for_retiring_cache() {
    let root = tempfile::tempdir().unwrap();
    let defaults = AppPaths::new(
        root.path().join("config"),
        root.path().join("data"),
        root.path().join("cache"),
    );
    let paths = booru_storage::open_profile(&defaults).unwrap();
    let (cache, _) = cache(&paths).unwrap();
    drop(paths);
    let retiring = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        drop(cache)
    });
    let backup = root.path().join("backup");
    let result = exclusive(defaults, Action::Backup {}, backup.clone(), None);
    retiring.join().unwrap();
    result.unwrap();
    assert!(backup.join("manifest.json").is_file());
}
