use super::{Bridge, Error, Reply, Result, write_exchange};
use crate::diagnostics;
use serde_json::json;
use tauri::WebviewWindow;
use tauri_plugin_dialog::DialogExt;

pub(super) fn logs(clear: bool) -> Reply {
    if clear {
        diagnostics::clear();
    }
    Reply::Service(json!({"entries":diagnostics::entries()}))
}
pub(super) async fn save(
    window: &WebviewWindow,
    state: &Bridge,
    client: &str,
    text: String,
    name: &str,
) -> Result<Reply> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    window
        .dialog()
        .file()
        .set_parent(window)
        .add_filter("JSON", &["json"])
        .set_file_name(name)
        .save_file(move |path| {
            let _ = tx.send(path);
        });
    let Some(path) = rx.await.map_err(|_| Error::Unavailable)? else {
        return Ok(Reply::Done);
    };
    let path = path.into_path().map_err(|_| Error::InvalidFolder)?;
    state.with_settings(client, |_| Ok(()))?;
    tokio::task::spawn_blocking(move || write_exchange(&path, &text, "json"))
        .await
        .map_err(|_| Error::Unavailable)??;
    Ok(Reply::Done)
}
