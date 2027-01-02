mod capabilities;
mod clipboard;
mod diagnostics;
mod dto;
mod local_stream;
pub(crate) mod media;
#[cfg(any(test, feature = "bridge-offline"))]
mod offline;
mod open;
mod preview;
mod session;
#[cfg(target_os = "linux")]
pub(crate) use session::viewer::Lease;
#[cfg(test)]
mod tests;
mod windows;

use booru_core::PageRequest;
use dto::{Command, Error, Event, Reply, Result};
#[cfg(feature = "bridge-offline")]
use offline::start;
#[cfg(not(feature = "bridge-offline"))]
use session::online as start;
use session::{Previews, Session};
use std::sync::Mutex;
use tauri::{Manager, WebviewWindow, ipc::Channel};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::OnceCell;

#[derive(Default)]
struct Bridge {
    library: tokio::sync::Mutex<()>,
    sweep: tokio::sync::Mutex<()>,
    session: OnceCell<Mutex<Option<Session>>>,
    previews: Previews,
    credentials: tokio::sync::Mutex<()>,
}

impl Bridge {
    async fn sweep(
        &self,
        client: &str,
        sample: impl Future<Output = Option<u64>>,
    ) -> Result<Reply> {
        let generation = self.with_client(client, |s| Ok(s.measure()))?;
        let Ok(_sweep) = self.sweep.try_lock() else {
            return Ok(Reply::Swept { tab: None });
        };
        let used = if generation.is_some() {
            sample.await
        } else {
            None
        };
        self.with_client(client, |s| {
            let used = used.filter(|_| s.measure() == generation);
            s.sweep(used)
        })
    }

    fn open_post_page(
        &self,
        scope: &str,
        selection: &str,
        launch: impl FnOnce(open::Page) -> Result<Reply>,
    ) -> Result<Reply> {
        let page = self.with_client(scope, |s| s.public_page(selection))?;
        launch(page)
    }

    fn copy_post(
        &self,
        scope: &str,
        selection: &str,
        field: clipboard::Field,
        write: impl FnOnce(&str) -> Result<()>,
    ) -> Result<Reply> {
        self.with_client(scope, |s| {
            let text = s.copy_post(selection, field)?;
            clipboard::validate(&text)?;
            write(&text)?;
            Ok(Reply::Done)
        })
    }

    // Restrict the lock to synchronous state transitions, even for long requests.
    fn with_client<T>(&self, client: &str, f: impl FnOnce(&mut Session) -> Result<T>) -> Result<T> {
        let mut guard = self.session.get().ok_or(Error::Stale)?.lock().unwrap();
        let session = guard.as_mut().ok_or(Error::Stale)?;
        session.check_client(client)?;
        f(session)
    }

    fn aux(&self, label: &str, client: &str, cmd: Command) -> Result<Reply> {
        let mut guard = self.session.get().ok_or(Error::Stale)?.lock().unwrap();
        guard.as_mut().ok_or(Error::Stale)?.aux(label, client, cmd)
    }
    // A native dialog can outlive its tab or the owner's preference revision.
    fn finish_choice(
        &self,
        scope: &str,
        key: &str,
        revision: &str,
        path: Option<std::path::PathBuf>,
        permanent: bool,
    ) -> Result<Reply> {
        let Some(path) = path else {
            return Ok(Reply::Done);
        };
        if path.to_str().is_none() {
            return Err(Error::InvalidFolder);
        }
        if !permanent {
            return self.with_client(scope, |s| {
                if s.begin_choice(key)? != revision {
                    return Err(Error::Stale);
                }
                s.enqueue(key, Some(path))
            });
        }
        let writer = self.with_client(scope, |s| {
            if s.begin_choice(key)? != revision {
                return Err(Error::Stale);
            }
            Ok(s.directory_writer())
        })?;
        let result = session::preferences::persist_directory(&writer, revision, path);
        let mut guard = self.session.get().ok_or(Error::Stale)?.lock().unwrap();
        let s = guard.as_mut().ok_or(Error::Stale)?;
        if result.is_ok() {
            s.broadcast_preferences()
        }
        let saved = result?;
        s.check_client(scope)?;
        if s.begin_choice(key)? != saved {
            return Err(Error::Stale);
        }
        s.enqueue(key, None)
    }

    fn prevent_close(&self) -> bool {
        // An initialized, empty session is in exclusive maintenance until restart.
        self.session.get().is_some_and(|s| {
            s.lock()
                .unwrap()
                .as_mut()
                .is_none_or(Session::prevent_close)
        })
    }
    fn shutdown(&self) {
        if let Some(session) = self.session.get() {
            let mut retired = session.lock().unwrap().take();
            if let Some(s) = retired.as_mut() {
                s.revoke_bookmark_commit();
            }
            #[cfg(all(windows, any(test, feature = "bridge-offline")))]
            let offline_root = retired.as_mut().and_then(|s| s.offline_root.take());
            drop(retired);
            #[cfg(all(windows, any(test, feature = "bridge-offline")))]
            if let Some(root) = offline_root {
                offline::cleanup(root);
            }
        }
        let mut registry = self.previews.lock().unwrap();
        registry.clear_local();
        registry.clear_library();
        registry.replace(std::iter::empty());
    }

    fn with_settings<T>(
        &self,
        client: &str,
        action: impl FnOnce(&mut Session) -> Result<T>,
    ) -> Result<T> {
        let mut guard = self.session.get().ok_or(Error::Stale)?.lock().unwrap();
        let session = guard.as_mut().ok_or(Error::Stale)?;
        session.check_settings(client)?;
        action(session)
    }

    async fn replace_gelbooru(
        &self,
        client: &str,
        verify: impl Future<Output = Result<()>>,
        persist: impl FnOnce() -> Result<()> + Send + 'static,
    ) -> Result<Reply> {
        self.with_settings(client, |_| Ok(()))?;
        let _write = self.credentials.lock().await;
        self.with_settings(client, |_| Ok(()))?;
        verify.await?;
        // Closing Settings before verification succeeds cancels the write.
        self.with_settings(client, |_| Ok(()))?;
        tokio::task::spawn_blocking(persist)
            .await
            .map_err(|_| Error::CredentialStore)??;
        let mut session = self.session.get().ok_or(Error::Stale)?.lock().unwrap();
        let session = session.as_mut().ok_or(Error::Stale)?;
        session.account_changed();
        session.check_settings(client)?;
        Ok(Reply::Done)
    }

    async fn save_gelbooru(&self, client: &str, user_id: String, api_key: String) -> Result<Reply> {
        use booru_api::gelbooru::GelbooruProvider;
        self.with_settings(client, |_| Ok(()))?;
        let provider =
            GelbooruProvider::new(&user_id, &api_key).map_err(|_| Error::InvalidCredentials)?;
        #[cfg(not(feature = "bridge-offline"))]
        {
            use booru_core::Provider;
            use booru_storage::SiteCredentials;
            let site = provider.site_id().clone();
            let credentials = SiteCredentials {
                account: user_id.trim().into(),
                api_key: api_key.trim().into(),
            };
            self.replace_gelbooru(
                client,
                async move {
                    provider
                        .suggest_tags("landsc", std::num::NonZeroU32::MIN)
                        .await
                        .map(|_| ())
                        .map_err(|e| match e {
                            booru_core::ProviderError::AccessDenied { .. } => {
                                Error::InvalidCredentials
                            }
                            other => other.into(),
                        })
                },
                move || credentials.save(&site).map_err(|_| Error::CredentialStore),
            )
            .await
        }
        #[cfg(feature = "bridge-offline")]
        {
            drop(provider);
            let verified = if api_key == "offlinefixture" {
                Ok(())
            } else {
                Err(Error::InvalidCredentials)
            };
            self.replace_gelbooru(client, std::future::ready(verified), || Ok(()))
                .await
        }
    }

    async fn call(&self, client: &str, command: Command) -> Result<Reply> {
        match command {
            cmd @ (Command::LocalMediaPreview { .. }
            | Command::LocalMediaView { .. }
            | Command::LocalMediaList { .. }
            | Command::LocalMediaOpen { .. }
            | Command::LocalMediaImport { .. }
            | Command::LocalMediaRelink { key: Some(_), .. }
            | Command::LocalMediaAddDownload { .. }) => self.local_media(client, cmd, None).await,
            Command::BookmarkArt { selection } => self.bookmark_art(client, selection).await,
            cmd @ (Command::BookmarkPrepare { .. }
            | Command::BookmarkSave { .. }
            | Command::BookmarkList { .. }
            | Command::BookmarkKeys { .. }
            | Command::BookmarkRemove { .. }
            | Command::BookmarkVisible { .. }
            | Command::BookmarkInspect { .. }
            | Command::BookmarkEdit { .. }
            | Command::BookmarkRelease) => {
                let operation = match &cmd {
                    Command::BookmarkPrepare { .. } => "prepare",
                    Command::BookmarkSave { .. } => "save",
                    Command::BookmarkList { .. } => "list",
                    Command::BookmarkKeys { .. } => "keys",
                    Command::BookmarkRemove { .. } => "remove",
                    Command::BookmarkVisible { .. } | Command::BookmarkInspect { .. } => "preview",
                    Command::BookmarkEdit { .. } => "edit",
                    _ => "release",
                };
                let result = self.bookmarks(client, cmd, None).await;
                if matches!(result, Err(Error::FileFailed)) {
                    crate::diagnostics::event(
                        "ERROR",
                        "bookmarks",
                        operation,
                        "database_write_or_read_failed",
                    );
                }
                result
            }
            Command::Open { site } => {
                #[cfg(not(feature = "bridge-offline"))]
                let _guard = if site == "gelbooru" {
                    Some(self.credentials.lock().await)
                } else {
                    None
                };
                let (create, generation) =
                    self.with_client(client, |s| Ok((s.provider, s.account_generation())))?;
                let provider = tokio::task::spawn_blocking(move || create(&site))
                    .await
                    .map_err(|_| Error::Unavailable)??;
                self.with_client(client, |s| s.open(provider, generation))
            }
            Command::SaveGelbooru { .. } => Err(Error::AccessDenied),
            Command::Search {
                context,
                revision,
                tags,
                record_history,
                page,
                size,
            } => {
                let request = self.with_client(client, |s| {
                    let search =
                        s.search(&context, revision, tags, PageRequest { number: page, size })?;
                    if record_history {
                        s.record_confirmed_search();
                    }
                    Ok(search)
                })?;
                let result = request.await;
                self.with_client(client, |s| s.finish(&context, revision, result))
            }
            Command::LoadMore {
                context,
                revision,
                after,
            } => {
                let request =
                    self.with_client(client, |s| s.load_more(&context, revision, after))?;
                let result = request.await;
                self.with_client(client, |s| s.finish(&context, revision, result))
            }
            other => self.with_client(client, |s| s.execute(other)),
        }
    }
}

#[derive(serde::Serialize)]
struct Connection {
    client: String,
    context: String,
    capabilities: capabilities::Capabilities,
}

#[tauri::command]
async fn bridge_connect(
    window: WebviewWindow,
    state: tauri::State<'_, Bridge>,
    events: Channel<Event>,
) -> Result<Connection> {
    if !matches!(window.label(), "main" | "viewer" | "settings") {
        return Err(Error::AccessDenied);
    }
    let session = state
        .session
        .get_or_try_init(|| async {
            let previews = state.previews.clone();
            let session = tokio::task::spawn_blocking(move || start(previews))
                .await
                .map_err(|_| Error::Unavailable)??;
            Ok::<_, Error>(Mutex::new(Some(session)))
        })
        .await?;
    let capabilities = tokio::task::spawn_blocking(capabilities::Capabilities::current)
        .await
        .map_err(|_| Error::Unavailable)?;
    #[cfg(windows)]
    let capabilities = {
        let mut capabilities = capabilities;
        if let Some(main) = window.get_webview_window("main")
            && crate::memory::supported(&main).await == Some(false)
        {
            capabilities.memory = capabilities::Availability::MemoryMeasurementUnavailable;
        }
        capabilities
    };
    let mut guard = session.lock().unwrap();
    let session = guard.as_mut().ok_or(Error::Stale)?;
    let client = session.attach(window.label(), events)?;
    Ok(Connection {
        client,
        context: if window.label() == "main" {
            session.generation().to_string()
        } else {
            String::new()
        },
        capabilities,
    })
}
#[tauri::command]
async fn bridge_call(
    window: WebviewWindow,
    state: tauri::State<'_, Bridge>,
    client: String,
    context: String,
    command: serde_json::Value,
) -> Result<Reply> {
    let command = serde_json::from_value(command).map_err(|_| Error::InvalidArguments)?;
    let label = window.label();
    if label == "settings" {
        match command {
            Command::CloseSettings => {
                state.with_settings(&client, |_| Ok(()))?;
                window.close().map_err(|_| Error::Unavailable)?;
                return Ok(Reply::Done);
            }
            Command::Service { action } => {
                return session::storage::run(window, &state, &client, action).await;
            }
            Command::SaveGelbooru { user_id, api_key } => {
                return state.save_gelbooru(&client, user_id, api_key).await;
            }
            Command::TransferStyle { theme, document } => {
                state.with_settings(&client, |_| Ok(()))?;
                let export = document.map(|s| portable(&s, theme)).transpose()?;
                let (send, recv) = tokio::sync::oneshot::channel();
                let file = window
                    .dialog()
                    .file()
                    .set_parent(&window)
                    .add_filter("JSON", &["json"]);
                let done = move |p| {
                    let _ = send.send(p);
                };
                if export.is_some() {
                    file.set_file_name(if theme { "theme.json" } else { "profile.json" })
                        .save_file(done)
                } else {
                    file.pick_file(done)
                }
                let Some(path) = recv.await.map_err(|_| Error::Unavailable)? else {
                    return Ok(Reply::Imported { text: None });
                };
                let path = path.into_path().map_err(|_| Error::InvalidArguments)?;
                state.with_settings(&client, |_| Ok(()))?;
                let text = tokio::task::spawn_blocking(move || {
                    if let Some(data) = export {
                        write_exchange(&path, &data, "json")?;
                        Ok(None)
                    } else {
                        portable(&read_exchange(&path, 1024 * 1024)?, theme).map(Some)
                    }
                })
                .await
                .map_err(|_| Error::Unavailable)??;
                return state.with_settings(&client, |_| Ok(Reply::Imported { text }));
            }
            Command::ImportRules | Command::ExportRules { .. } => {
                let export = matches!(command, Command::ExportRules { .. });
                state.with_settings(&client, |_| Ok(()))?;
                let (send, recv) = tokio::sync::oneshot::channel();
                let file = window
                    .dialog()
                    .file()
                    .set_parent(&window)
                    .add_filter("Text", &["txt"]);
                let done = move |path| {
                    let _ = send.send(path);
                };
                if export {
                    file.set_file_name("blacklist.txt").save_file(done)
                } else {
                    file.pick_file(done)
                }
                let Some(path) = recv.await.map_err(|_| Error::Unavailable)? else {
                    return Ok(Reply::Imported { text: None });
                };
                let path = path.into_path().map_err(|_| Error::InvalidArguments)?;
                let app = window.app_handle().clone();
                return tokio::task::spawn_blocking(move || {
                    let bridge = app.state::<Bridge>();
                    if let Command::ExportRules { scope, revision } = command {
                        let text =
                            bridge.with_settings(&client, |s| s.export_text(&scope, &revision))?;
                        write_rules(&path, &text)?;
                        Ok(Reply::Done)
                    } else {
                        let text = read_rules(&path)?;
                        bridge.with_settings(&client, |_| Ok(Reply::Imported { text: Some(text) }))
                    }
                })
                .await
                .map_err(|_| Error::Unavailable)?;
            }
            Command::PickPreferenceFolder => {
                state.with_settings(&client, |_| Ok(()))?;
                let choice = pick_folder(&window).await?;
                return state.with_settings(&client, |s| s.new_preference_folder(&client, choice));
            }
            other => {
                let app = window.app_handle().clone();
                return tokio::task::spawn_blocking(move || {
                    app.state::<Bridge>().aux("settings", &client, other)
                })
                .await
                .map_err(|_| Error::Unavailable)?;
            }
        }
    }
    if label != "main" {
        return state.aux(label, &client, command);
    }
    let scope = format!("{client}:{context}");
    capabilities::Capabilities::current()
        .check_main(&command, || state.with_client(&scope, |_| Ok(())))?;
    match command {
        Command::LocalMediaRemove {
            entries,
            delete_files,
        } => {
            state
                .remove_media(&scope, entries, delete_files, |language, paths| {
                    confirm_media_deletion(window, language, paths)
                })
                .await
        }
        cmd @ (Command::LocalMediaScan | Command::LocalMediaRelink { key: None, .. }) => {
            let revision = state.begin_media_choice(&scope)?;
            let chosen = if matches!(cmd, Command::LocalMediaScan) {
                pick_folder(&window).await?
            } else {
                let (send, receive) = tokio::sync::oneshot::channel();
                window
                    .dialog()
                    .file()
                    .set_parent(&window)
                    .pick_file(move |path| {
                        let _ = send.send(path);
                    });
                receive
                    .await
                    .map_err(|_| Error::Unavailable)?
                    .map(|path| path.into_path().map_err(|_| Error::FileChanged))
                    .transpose()?
            };
            let Some(path) = chosen else {
                return Ok(Reply::Done);
            };
            state.local_media(&scope, cmd, Some((revision, path))).await
        }
        Command::Sweep => state.sweep(&scope, crate::memory::sample(&window)).await,
        #[cfg(target_os = "linux")]
        Command::Viewer {
            selection,
            original,
            detached,
            menu,
        } => session::viewer::open(window, scope, selection, detached, menu, original, None).await,
        #[cfg(target_os = "linux")]
        Command::PlaybackOpen {
            selection,
            original,
            bounds,
            menu,
        } => {
            session::viewer::open(
                window,
                scope,
                selection,
                false,
                menu,
                original,
                Some(bounds),
            )
            .await
        }
        cmd @ (Command::BookmarkImport { .. } | Command::BookmarkExport { .. }) => {
            state.with_client(&scope, |_| Ok(()))?;
            let (send, recv) = tokio::sync::oneshot::channel();
            let file = window
                .dialog()
                .file()
                .set_parent(&window)
                .add_filter("JSON", &["json"]);
            let done = move |path| {
                let _ = send.send(path);
            };
            if matches!(cmd, Command::BookmarkExport { .. }) {
                file.set_file_name("bookmarks.json").save_file(done)
            } else {
                file.pick_file(done)
            }
            let Some(file) = recv.await.map_err(|_| Error::Unavailable)? else {
                return Ok(Reply::Done);
            };
            state
                .bookmarks(
                    &scope,
                    cmd,
                    Some(file.into_path().map_err(|_| Error::InvalidArguments)?),
                )
                .await
        }
        Command::OpenSettings | Command::LocateRule { .. } => {
            if let Command::LocateRule { selection, id } = command {
                state.with_client(&scope, |s| s.locate(&selection, id))?;
            }
            state.with_client(&scope, |_| Ok(()))?;
            let app = window.app_handle().clone();
            let (done, ready) = tokio::sync::oneshot::channel();
            window
                .run_on_main_thread(move || {
                    let _ = done.send(crate::window_state::open_settings(&app));
                })
                .map_err(|_| Error::Unavailable)?;
            ready
                .await
                .map_err(|_| Error::Unavailable)?
                .map_err(|_| Error::Unavailable)?;
            Ok(Reply::Done)
        }
        Command::PickPreferenceFolder => {
            state.with_client(&scope, |_| Ok(()))?;
            let choice = pick_folder(&window).await?;
            state.with_client(&scope, |s| s.new_preference_folder(&client, choice))
        }
        command @ Command::EditPreferences { .. } => {
            let app = window.app_handle().clone();
            tokio::task::spawn_blocking(move || {
                app.state::<Bridge>()
                    .with_client(&scope, |s| s.execute(command))
            })
            .await
            .map_err(|_| Error::Unavailable)?
        }
        Command::OpenSaved { job_id } => {
            let file = state.with_client(&scope, |s| s.saved(&job_id))?;
            tokio::task::spawn_blocking(move || open::saved_file(&file))
                .await
                .map_err(|_| Error::OpenFailed)?
        }
        Command::CopyPost { selection, field } => {
            let owner = window.clone();
            let (send, recv) = tokio::sync::oneshot::channel();
            window
                .run_on_main_thread(move || {
                    let result =
                        owner
                            .state::<Bridge>()
                            .copy_post(&scope, &selection, field, |text| {
                                clipboard::write(&owner, text)
                            });
                    let _ = send.send(result);
                })
                .map_err(|_| Error::ClipboardFailed)?;
            recv.await.map_err(|_| Error::ClipboardFailed)?
        }
        Command::OpenPost { selection } => {
            let app = window.app_handle().clone();
            tokio::task::spawn_blocking(move || {
                app.state::<Bridge>()
                    .open_post_page(&scope, &selection, open::page)
            })
            .await
            .map_err(|_| Error::OpenFailed)?
        }
        Command::SaveAs {
            selection,
            permanent,
        } => {
            let revision = state.with_client(&scope, |s| s.begin_choice(&selection))?;
            let choice = pick_folder(&window).await?;
            let app = window.app_handle().clone();
            tokio::task::spawn_blocking(move || {
                app.state::<Bridge>()
                    .finish_choice(&scope, &selection, &revision, choice, permanent)
            })
            .await
            .map_err(|_| Error::Unavailable)?
        }
        Command::EnqueueBatch {
            token,
            selections,
            choose_folder: true,
        } => {
            state.with_client(&scope, |s| s.validate_batch(&token, &selections))?;
            let Some(path) = pick_folder(&window).await? else {
                return Ok(Reply::Done);
            };
            if path.to_str().is_none() {
                return Err(Error::InvalidFolder);
            }
            state.with_client(&scope, |s| s.enqueue_batch(&token, selections, Some(path)))
        }
        Command::CancelAndQuit => {
            let mut jobs = state.with_client(&scope, |s| Ok(s.cancel_all()))?;
            jobs.wait_for(|v| v.iter().all(|j| !j.state.active()))
                .await
                .map_err(|_| Error::Unavailable)?;
            window.close().map_err(|_| Error::Unavailable)?;
            Ok(Reply::Done)
        }
        other => state.call(&scope, other).await,
    }
}

async fn confirm_media_deletion(
    window: WebviewWindow,
    language: booru_storage::Language,
    paths: Vec<std::path::PathBuf>,
) -> bool {
    use booru_storage::Language;
    use tauri_plugin_dialog::{MessageDialogButtons, MessageDialogKind};
    let count = paths.len();
    let (title, warning, delete, cancel) = match language {
        Language::English => (
            "Delete from disk",
            format!("Permanently delete the selected files ({count})? This cannot be undone."),
            "Delete",
            "Cancel",
        ),
        Language::Russian => (
            "Удалить с диска",
            format!(
                "Удалить выбранные файлы безвозвратно ({count})? Отменить это действие нельзя."
            ),
            "Удалить",
            "Отмена",
        ),
    };
    let mut lines = paths
        .iter()
        .take(4)
        .map(|p| p.to_string_lossy().replace(['\n', '\r'], " "))
        .collect::<Vec<_>>();
    if count > lines.len() {
        lines.push("…".into());
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    window
        .dialog()
        .message(format!("{warning}\n\n{}", lines.join("\n")))
        .title(title)
        .parent(&window)
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            delete.into(),
            cancel.into(),
        ))
        .show(move |ok| {
            let _ = tx.send(ok);
        });
    rx.await.unwrap_or(false)
}

async fn pick_folder(window: &WebviewWindow) -> Result<Option<std::path::PathBuf>> {
    let (send, receive) = tokio::sync::oneshot::channel();
    window
        .dialog()
        .file()
        .set_parent(window)
        .pick_folder(move |path| {
            let _ = send.send(path);
        });
    receive
        .await
        .map_err(|_| Error::Unavailable)?
        .map(|path| path.into_path().map_err(|_| Error::InvalidFolder))
        .transpose()
}

pub fn install(builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    builder
        .plugin(tauri_plugin_dialog::init())
        .manage(Bridge::default())
        .on_window_event(|window, event| {
            if window.label() != "main" {
                if matches!(event, tauri::WindowEvent::Destroyed)
                    && let Some(m) = window.state::<Bridge>().session.get()
                    && let Some(s) = m.lock().unwrap().as_mut()
                {
                    s.detach(window.label());
                }
                return;
            }
            let bridge = window.state::<Bridge>();
            match event {
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    if bridge.prevent_close() {
                        api.prevent_close();
                    }
                }
                tauri::WindowEvent::Destroyed => {
                    bridge.shutdown();
                    for label in ["settings", "viewer"] {
                        if let Some(aux) = window.get_webview_window(label) {
                            let _ = aux.destroy();
                        }
                    }
                }
                _ => {}
            }
        })
        .register_asynchronous_uri_scheme_protocol("booru-preview", |ctx, request, responder| {
            let bridge = ctx.app_handle().state::<Bridge>();
            let registry = bridge.previews.clone();
            let label = ctx.webview_label();
            if request.uri().path().starts_with("/media/") {
                let grant = registry.lock().unwrap().local_grant(label, &request);
                tauri::async_runtime::spawn_blocking(move || {
                    responder.respond(local_stream::respond(grant, &request));
                });
            } else {
                let response = registry.lock().unwrap().response(label, &request);
                responder.respond(response);
            }
        })
        .invoke_handler(tauri::generate_handler![bridge_connect, bridge_call])
}

fn read_rules(path: &std::path::Path) -> Result<String> {
    read_exchange(path, 8 * 1024 * 1024)
}
fn read_exchange(path: &std::path::Path, limit: usize) -> Result<String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|_| Error::Unavailable)?;
    let mut text = String::new();
    file.take(limit as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|_| Error::InvalidArguments)?;
    if text.len() > limit {
        return Err(Error::InvalidArguments);
    }
    Ok(text.trim_start_matches('\u{feff}').to_owned())
}
fn write_rules(path: &std::path::Path, text: &str) -> Result<()> {
    write_exchange(path, text, "txt")
}
fn write_exchange(path: &std::path::Path, text: &str, extension: &str) -> Result<()> {
    use std::io::Write;
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
    {
        return Err(Error::InvalidArguments);
    }
    let mut file = tempfile::NamedTempFile::new_in(path.parent().ok_or(Error::InvalidArguments)?)
        .map_err(|_| Error::Unavailable)?;
    file.write_all(text.as_bytes())
        .map_err(|_| Error::Unavailable)?;
    file.persist(path).map_err(|_| Error::Unavailable)?;
    Ok(())
}

fn portable(text: &str, theme: bool) -> Result<String> {
    use booru_storage::personalization::{Profile, Skin};
    #[derive(serde::Serialize, serde::Deserialize)]
    #[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
    enum Document {
        Profile { version: u8, payload: Profile },
        Theme { version: u8, payload: Box<Skin> },
    }
    if text.len() > 1024 * 1024 {
        return Err(Error::InvalidArguments);
    }
    let doc = serde_json::from_str(text).map_err(|_| Error::InvalidArguments)?;
    match &doc {
        Document::Profile {
            version: 1,
            payload,
        } if !theme && payload.valid() => (),
        Document::Theme {
            version: 1,
            payload,
        } if theme && payload.valid() => (),
        _ => return Err(Error::InvalidArguments),
    }
    serde_json::to_string_pretty(&doc).map_err(|_| Error::InvalidArguments)
}
