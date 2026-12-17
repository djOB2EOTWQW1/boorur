#[cfg(feature = "bench-assets")]
mod assets;
mod images;
#[cfg(not(feature = "bench-assets"))]
mod protocol;

#[cfg(feature = "bench-assets")]
use assets::Store;
#[cfg(not(feature = "bench-assets"))]
use protocol::Store;
use serde_json::{Value, json};
use std::sync::Mutex;
use tauri::{Manager, WebviewWindow};

type Storage = Mutex<Option<Store>>;

#[tauri::command]
fn settings() -> Value {
    json!({"run":std::env::var("BOORU_BENCH").unwrap_or_default(),
        "bytes":images::samples().map(|(bytes,_,_)|bytes.len()).sum::<usize>()})
}

#[tauri::command]
async fn prepare(state: tauri::State<'_, Storage>) -> Result<Vec<images::Preview>, String> {
    state
        .lock()
        .unwrap()
        .as_mut()
        .ok_or("closed")?
        .prepare()
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn view(window: WebviewWindow, action: &str) -> Result<Value, String> {
    let result = match action {
        "normal" => window.unmaximize(),
        "max" => window.maximize(),
        "full" => window.set_fullscreen(true),
        "leave" => window.set_fullscreen(false),
        "100" => window.set_zoom(1.0),
        "125" => window.set_zoom(1.25),
        "150" => window.set_zoom(1.5),
        "size" => {
            return Ok(
                json!({"inner":window.inner_size().map_err(|e|e.to_string())?,
            "scale":window.scale_factor().map_err(|e|e.to_string())?}),
            );
        }
        _ => return Err("unknown".into()),
    };
    result.map(|_| Value::Null).map_err(|e| e.to_string())
}

#[tauri::command]
fn report(window: WebviewWindow, data: Value, done: bool) {
    println!("BENCH {data}");
    if done && std::env::var_os("BOORU_BENCH").is_some() {
        let _ = window.close();
    }
}

pub fn run() -> tauri::Result<()> {
    let builder = tauri::Builder::default();
    #[cfg(not(feature = "bench-assets"))]
    let builder = builder.register_uri_scheme_protocol("booru-preview", |ctx, request| {
        let state = ctx.app_handle().state::<Storage>();
        let store = state.lock().unwrap();
        match store.as_ref() {
            Some(data) if ctx.webview_label() == "main" => data.response(&request),
            _ => tauri::http::Response::builder()
                .status(404)
                .body(Vec::new())
                .unwrap(),
        }
    });
    builder
        .setup(|app| {
            #[cfg(feature = "bench-assets")]
            let store = {
                let store = Store::new()?;
                let scope = app.asset_protocol_scope();
                let dir = store.0.path();
                scope.allow_directory(dir, false)?;
                let sentinel = tempfile::NamedTempFile::new()?;
                std::fs::write(sentinel.path(), images::samples().next().unwrap().0)?;
                if scope.is_allowed(dir.join("..").join(sentinel.path().file_name().unwrap()))
                    || scope.is_allowed(sentinel.path())
                {
                    return Err("unexpected asset scope".into());
                }
                store
            };
            #[cfg(not(feature = "bench-assets"))]
            let store = Store::default();
            app.manage(Mutex::new(Some(store)));
            crate::window_state::open(app)
        })
        .invoke_handler(tauri::generate_handler![settings, prepare, view, report])
        .on_window_event(|window, event| {
            crate::window_state::record(window, event);
            if matches!(event, tauri::WindowEvent::Destroyed) {
                window.state::<Storage>().lock().unwrap().take();
            }
        })
        .run(tauri::generate_context!())
}
