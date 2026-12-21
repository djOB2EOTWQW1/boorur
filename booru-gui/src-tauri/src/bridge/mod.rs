mod dto;
#[cfg(any(test, feature = "bridge-offline"))]
mod offline;
mod preview;
mod session;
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
    session: OnceCell<Mutex<Option<Session>>>,
    previews: Previews,
    #[cfg(not(feature = "bridge-offline"))]
    credentials: tokio::sync::Mutex<()>,
}

impl Bridge {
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
    fn shutdown(&self) {
        if let Some(session) = self.session.get() {
            let retired = session.lock().unwrap().take();
            drop(retired);
        }
        self.previews.lock().unwrap().replace(std::iter::empty());
    }

    async fn call(&self, client: &str, command: Command) -> Result<Reply> {
        match command {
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
            Command::SaveGelbooru { user_id, api_key } => {
                self.with_client(client, |_| Ok(()))?;
                #[cfg(feature = "bridge-offline")]
                {
                    drop((user_id, api_key));
                    Err(Error::Unavailable)
                }
                #[cfg(not(feature = "bridge-offline"))]
                {
                    use booru_api::gelbooru::GelbooruProvider;
                    use booru_core::Provider;
                    use booru_storage::SiteCredentials;
                    let provider = GelbooruProvider::new(&user_id, &api_key)
                        .map_err(|_| Error::InvalidCredentials)?;
                    // Validate before replacing a working account. Never return credentials over IPC.
                    provider
                        .suggest_tags("landsc", std::num::NonZeroU32::MIN)
                        .await
                        .map_err(|e| match e {
                            booru_core::ProviderError::AccessDenied { .. } => {
                                Error::InvalidCredentials
                            }
                            other => other.into(),
                        })?;
                    let _write = self.credentials.lock().await;
                    self.with_client(client, |_| Ok(()))?;
                    let credentials = SiteCredentials {
                        account: user_id.trim().into(),
                        api_key: api_key.trim().into(),
                    };
                    tokio::task::spawn_blocking(move || credentials.save(provider.site_id()))
                        .await
                        .map_err(|_| Error::CredentialStore)??;
                    let mut guard = self.session.get().ok_or(Error::Stale)?.lock().unwrap();
                    let session = guard.as_mut().ok_or(Error::Stale)?;
                    let owner = session.check_client(client);
                    let reply = session.account_changed();
                    owner.map(|_| reply)
                }
            }
            Command::Search {
                context,
                revision,
                tags,
                page,
                size,
            } => {
                let request = self.with_client(client, |s| {
                    s.search(&context, revision, tags, PageRequest { number: page, size })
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
            Command::Download { selection } => {
                let request = self.with_client(client, |s| s.download(&selection))?;
                let reply = request.await;
                self.with_client(client, |s| {
                    s.validate_download(&selection)?;
                    reply
                })
            }
            other => self.with_client(client, |s| s.execute(other)),
        }
    }
}

#[tauri::command]
async fn bridge_connect(
    window: WebviewWindow,
    state: tauri::State<'_, Bridge>,
    events: Channel<Event>,
) -> Result<String> {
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
    let mut guard = session.lock().unwrap();
    let session = guard.as_mut().ok_or(Error::Stale)?;
    let client = session.attach(window.label(), events)?;
    Ok(if window.label() == "main" {
        session.scope()
    } else {
        client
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
    if window.label() != "main" {
        return state.aux(window.label(), &client, command);
    }
    let client = format!("{client}:{context}");
    match command {
        Command::SelectFolder {} => {
            state.with_client(&client, |_| Ok(()))?;
            let (send, recv) = tokio::sync::oneshot::channel();
            window
                .dialog()
                .file()
                .set_parent(&window)
                .pick_folder(move |path| {
                    let _ = send.send(path);
                });
            let choice = recv.await.map_err(|_| Error::Unavailable)?;
            state.with_client(&client, |s| match choice {
                Some(path) => {
                    s.set_folder(Some(path.into_path().map_err(|_| Error::InvalidFolder)?))
                }
                None => Ok(s.folder()),
            })
        }
        Command::CancelAndQuit => {
            let mut jobs = state.with_client(&client, |s| Ok(s.cancel_all()))?;
            jobs.wait_for(|v| v.iter().all(|j| !j.state.active()))
                .await
                .map_err(|_| Error::Unavailable)?;
            window.close().map_err(|_| Error::Unavailable)?;
            Ok(Reply::Done)
        }
        other => state.call(&client, other).await,
    }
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
                    if let Some(session) = bridge.session.get()
                        && let Some(s) = session.lock().unwrap().as_mut()
                        && s.prevent_close()
                    {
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
        .register_uri_scheme_protocol("booru-preview", |ctx, request| {
            let bridge = ctx.app_handle().state::<Bridge>();
            bridge
                .previews
                .lock()
                .unwrap()
                .response(ctx.webview_label(), &request)
        })
        .invoke_handler(tauri::generate_handler![bridge_connect, bridge_call])
}
