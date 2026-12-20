mod media;
mod mpv;
mod surface;

use gtk::prelude::*;
use media::{Images, fixture, read_image};
use serde::Deserialize;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::fs::File;
use std::path::PathBuf;
use std::sync::Mutex;
use surface::Surface;
use tauri::{Manager, WebviewWindow};

thread_local! {
    static GUI: RefCell<Probe> = RefCell::new(Probe::default());
}

#[derive(Default)]
struct Probe {
    tab: u32,
    surface: Option<Surface>,
}

#[derive(Deserialize)]
struct Operation {
    action: String,
    tab: u32,
    index: Option<u32>,
    renderer: Option<String>,
    detached: Option<bool>,
}

struct Catalog(PathBuf);

#[tauri::command]
async fn media_operation(window: WebviewWindow, operation: Operation) -> Result<Value, String> {
    if window.label() != "main" || operation.tab > 1 {
        return Err("invalid window or tab".into());
    }
    let (send, receive) = tokio::sync::oneshot::channel();
    let ui = window.clone();
    window
        .run_on_main_thread(move || {
            if operation.action == "measureMinimize" {
                let active = GUI.with_borrow(|probe| probe.tab == operation.tab);
                if !active {
                    let _ = send.send(Err("inactive tab".into()));
                    return;
                }
                if let Err(error) = ui.minimize() {
                    let _ = send.send(Err(error.to_string()));
                    return;
                }
                // Restore via GTK so the measured transition does not depend on
                // JavaScript timers in the minimized WebView.
                gtk::glib::timeout_add_local_once(
                    std::time::Duration::from_millis(250),
                    move || {
                        let mut status = operation;
                        status.action = "status".into();
                        let result = GUI.with_borrow_mut(|probe| probe.apply(&ui, status));
                        let restored = ui.unminimize().map_err(|error| error.to_string());
                        let _ = send.send(restored.and(result));
                    },
                );
                return;
            }
            let result = GUI.with_borrow_mut(|probe| probe.apply(&ui, operation));
            let _ = send.send(result);
        })
        .map_err(|error| error.to_string())?;
    receive.await.map_err(|_| "probe closed".to_string())?
}

impl Probe {
    fn revoke(&mut self, window: &WebviewWindow) {
        window.state::<Mutex<Images>>().lock().unwrap().revoke();
        self.surface.take();
    }

    fn apply(&mut self, window: &WebviewWindow, op: Operation) -> Result<Value, String> {
        match op.action.as_str() {
            "activate" => {
                self.revoke(window);
                self.tab = op.tab;
                return Ok(Value::Null);
            }
            other if op.tab != self.tab && other != "settings" => return Err("inactive tab".into()),
            _ => {}
        }
        let images = window.state::<Mutex<Images>>();
        match op.action.as_str() {
            "settings" => Ok(json!({
                "run": std::env::var("BOORU_MEDIA_RUN").unwrap_or_default(),
                "count": media::COUNT,
                "backend": window.gtk_window().ok().and_then(|window| window.display().type_().name().split_whitespace().next().map(str::to_string)),
                "windowScale": window.scale_factor().ok(),
            })),
            "image" => {
                self.revoke(window);
                let catalog = window.state::<Catalog>();
                let path = fixture(&catalog.0, "image", op.index.ok_or("missing selection")?)?;
                let bytes = read_image(&path)?;
                let mut images = images.lock().unwrap();
                let uri = images.replace(op.tab, op.index.unwrap(), bytes)?;
                let (encoded, rgba) = images.stats();
                Ok(json!({"uri": uri, "encoded": encoded, "rgba": rgba}))
            }
            "video" => {
                self.revoke(window);
                let catalog = window.state::<Catalog>();
                let path = fixture(&catalog.0, "video", op.index.ok_or("missing selection")?)?;
                let source = File::open(path).map_err(|_| "video unavailable")?;
                if !source
                    .metadata()
                    .map_err(|_| "video unavailable")?
                    .is_file()
                {
                    return Err("video unavailable".into());
                }
                let gl = match op.renderer.as_deref() {
                    Some("gl") => true,
                    Some("sw") => false,
                    _ => return Err("unknown renderer".into()),
                };
                self.surface = Some(Surface::new(
                    window,
                    gl,
                    op.detached.unwrap_or(false),
                    source,
                )?);
                Ok(Value::Null)
            }
            "status" => {
                if self
                    .surface
                    .as_ref()
                    .is_some_and(|surface| surface.detached() && !surface.visible())
                {
                    self.surface.take();
                }
                let (encoded, rgba) = images.lock().unwrap().stats();
                let mut stats = self
                    .surface
                    .as_ref()
                    .map_or_else(|| json!({"videoActive": false}), Surface::stats);
                stats["encoded"] = json!(encoded);
                stats["rgba"] = json!(rgba);
                Ok(stats)
            }
            "revoke" => {
                self.revoke(window);
                Ok(Value::Null)
            }
            "background" => {
                if let Some(surface) = &self.surface {
                    surface.action("pause")?;
                }
                Ok(Value::Null)
            }
            "viewport" => {
                let (width, height) = match op.index {
                    Some(0) => (800, 500),
                    Some(1) => (1200, 800),
                    Some(2) => (2560, 1440),
                    _ => return Err("unknown viewport".into()),
                };
                window
                    .set_size(tauri::LogicalSize::new(width, height))
                    .map_err(|error| error.to_string())?;
                Ok(Value::Null)
            }
            "zoom" => {
                let zoom = match op.index {
                    Some(0) => 1.0,
                    Some(1) => 1.25,
                    _ => return Err("unknown zoom".into()),
                };
                window.set_zoom(zoom).map_err(|error| error.to_string())?;
                Ok(Value::Null)
            }
            "minimize" => {
                window.minimize().map_err(|error| error.to_string())?;
                Ok(Value::Null)
            }
            action => {
                self.surface
                    .as_ref()
                    .ok_or("no current player")?
                    .action(action)?;
                Ok(Value::Null)
            }
        }
    }
}

#[tauri::command]
fn media_report(window: WebviewWindow, data: Value, done: bool) {
    if window.label() == "main" && std::env::var_os("BOORU_MEDIA_RUN").is_some() {
        println!("MEDIA {data}");
        if done {
            let _ = window.close();
        }
    }
}

pub fn run() -> tauri::Result<()> {
    tauri::Builder::default()
        .register_uri_scheme_protocol("booru-probe", |ctx, request| {
            ctx.app_handle()
                .state::<Mutex<Images>>()
                .lock()
                .unwrap()
                .response(ctx.webview_label(), &request)
        })
        .setup(|app| {
            let root =
                std::env::var_os("BOORU_MEDIA_FIXTURES").ok_or("set BOORU_MEDIA_FIXTURES")?;
            app.manage(Catalog(PathBuf::from(root)));
            app.manage(Mutex::new(Images::default()));
            let mut config = app.config().app.windows[0].clone();
            config.maximized = false;
            config.title = "boorur media probe".into();
            let window = tauri::WebviewWindowBuilder::from_config(app, &config)?.build()?;
            let gtk_window = window.gtk_window()?;
            gtk_window.connect_window_state_event(|_, event| {
                if event
                    .new_window_state()
                    .contains(gtk::gdk::WindowState::ICONIFIED)
                {
                    GUI.with_borrow(|probe| {
                        if let Some(surface) = &probe.surface {
                            let _ = surface.action("pause");
                        }
                    });
                }
                gtk::glib::Propagation::Proceed
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main"
                && matches!(
                    event,
                    tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed
                )
            {
                GUI.with_borrow_mut(|probe| {
                    probe.surface.take();
                });
                window.state::<Mutex<Images>>().lock().unwrap().revoke();
            }
        })
        .invoke_handler(tauri::generate_handler![media_operation, media_report])
        .run(tauri::generate_context!())
}
