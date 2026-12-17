mod dto;
#[cfg(any(test, feature = "bridge-offline"))]
mod offline;
mod preview;
mod session;
#[cfg(test)]
mod tests;

use booru_core::PageRequest;
use dto::{Command, Error, Event, Reply, Result};
#[cfg(feature = "bridge-offline")]
use offline::start;
#[cfg(not(feature = "bridge-offline"))]
use session::online as start;
use session::{Previews, Session};
use std::sync::{Mutex, MutexGuard};
use tauri::{Manager, WebviewWindow, ipc::Channel};
use tokio::sync::OnceCell;

#[derive(Default)]
struct Bridge {
    session: OnceCell<Mutex<Session>>,
    previews: Previews,
}

impl Bridge {
    fn current(&self, client: &str) -> Result<MutexGuard<'_, Session>> {
        let session = self.session.get().ok_or(Error::Stale)?.lock().unwrap();
        session.check_client(client)?;
        Ok(session)
    }

    async fn call(&self, client: &str, command: Command) -> Result<Reply> {
        match command {
            Command::Search {
                context,
                revision,
                tags,
                page,
                size,
            } => {
                let request = self.current(client)?.search(
                    &context,
                    revision,
                    tags,
                    PageRequest { number: page, size },
                )?;
                let result = request.await;
                self.current(client)?.finish(&context, revision, result)
            }
            Command::Download { selection } => {
                let request = self.current(client)?.download(&selection)?;
                request.await
            }
            other => self.current(client)?.execute(other),
        }
    }
}

#[tauri::command]
async fn bridge_connect(
    window: WebviewWindow,
    state: tauri::State<'_, Bridge>,
    events: Channel<Event>,
) -> Result<String> {
    if window.label() != "main" {
        return Err(Error::AccessDenied);
    }
    let session = state
        .session
        .get_or_try_init(|| async {
            let previews = state.previews.clone();
            let session = tokio::task::spawn_blocking(move || start(previews))
                .await
                .map_err(|_| Error::Unavailable)??;
            Ok::<_, Error>(Mutex::new(session))
        })
        .await?;
    Ok(session.lock().unwrap().connect(events))
}

#[tauri::command]
async fn bridge_call(
    window: WebviewWindow,
    state: tauri::State<'_, Bridge>,
    client: String,
    command: serde_json::Value,
) -> Result<Reply> {
    if window.label() != "main" {
        return Err(Error::AccessDenied);
    }
    let command = serde_json::from_value(command).map_err(|_| Error::InvalidArguments)?;
    state.call(&client, command).await
}

pub fn install(builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    builder
        .manage(Bridge::default())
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
