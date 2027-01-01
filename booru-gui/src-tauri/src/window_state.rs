//! Persist the normal window bounds in logical pixels, separately from application settings.
use booru_storage::AppPaths;
use serde::{Deserialize, Serialize};
use std::{fs, io, sync::Mutex, time::Duration};
use tauri::{Manager, Monitor, WebviewWindowBuilder, Window, WindowEvent};
use tempfile::NamedTempFile;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
struct Geometry {
    width: u32,
    height: u32,
    position: Option<[i32; 2]>,
    maximized: bool,
}

struct Session {
    paths: Option<AppPaths>,
    geometry: Mutex<Geometry>,
    track_position: bool,
    pending: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
}

struct WorkArea {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

impl From<&Monitor> for WorkArea {
    fn from(monitor: &Monitor) -> Self {
        let scale = monitor.scale_factor();
        let area = monitor.work_area();
        let origin = area.position.to_logical(scale);
        let size = area.size.to_logical(scale);
        Self {
            x: origin.x,
            y: origin.y,
            width: size.width,
            height: size.height,
        }
    }
}

impl Geometry {
    fn load(paths: &AppPaths) -> Option<Self> {
        let bytes = fs::read(paths.window_state_file()).ok()?;
        let state: Self = serde_json::from_slice(&bytes).ok()?;
        (state.width >= 800 && state.height >= 500).then_some(state)
    }

    fn save(self, paths: &AppPaths) -> io::Result<()> {
        fs::create_dir_all(paths.config_dir())?;
        let mut file = NamedTempFile::new_in(paths.config_dir())?;
        serde_json::to_writer(&mut file, &self)?;
        file.persist(paths.window_state_file())?;
        Ok(())
    }

    fn fit(&mut self, monitors: &[WorkArea]) {
        let target = self.position.and_then(|[x, y]| {
            monitors.iter().find(|area| {
                x >= area.x
                    && y >= area.y
                    && x.abs_diff(area.x) < area.width
                    && y.abs_diff(area.y) < area.height
            })
        });
        if target.is_none() {
            // Let the window manager place a new window or recover a removed display.
            self.position = None;
        }
        let Some(area) = target.or_else(|| monitors.first()) else {
            return;
        };
        self.width = self.width.min(area.width.max(800));
        self.height = self.height.min(area.height.max(500));
        if let Some([x, y]) = &mut self.position {
            *x = (*x).min(
                area.x
                    .saturating_add_unsigned(area.width.saturating_sub(self.width)),
            );
            *y = (*y).min(
                area.y
                    .saturating_add_unsigned(area.height.saturating_sub(self.height)),
            );
        }
    }
}

fn supports_position() -> bool {
    // GTK on native Wayland reports (0, 0) regardless of the actual placement.
    !cfg!(target_os = "linux")
        || match std::env::var("GDK_BACKEND").as_deref() {
            Ok("x11") => true,
            Ok("wayland") => false,
            _ => std::env::var_os("WAYLAND_DISPLAY").is_none(),
        }
}

pub fn open(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let paths = if cfg!(any(
        feature = "gui-bench",
        feature = "packaging-spike",
        feature = "bridge-offline"
    )) {
        None
    } else {
        AppPaths::discover().ok()
    };
    let config = &app.config().app.windows[0];
    let mut geometry = paths.as_ref().and_then(Geometry::load).unwrap_or(Geometry {
        width: config.width as u32,
        height: config.height as u32,
        position: None,
        maximized: config.maximized,
    });
    let track_position = supports_position();
    if !track_position {
        geometry.position = None;
    }
    let monitors = app.available_monitors().unwrap_or_default();
    geometry.fit(&monitors.iter().map(WorkArea::from).collect::<Vec<_>>());

    let mut window = WebviewWindowBuilder::from_config(app, config)?
        .inner_size(geometry.width.into(), geometry.height.into())
        .maximized(geometry.maximized);
    if let Some([x, y]) = geometry.position {
        window = window.position(x.into(), y.into());
    }
    app.manage(Session {
        paths,
        geometry: Mutex::new(geometry),
        pending: Mutex::default(),
        track_position,
    });
    #[cfg(feature = "bridge-offline")]
    if let Ok(mode) =
        std::env::var("BOORU_SETTINGS_REPORT").or_else(|_| std::env::var("BOORU_BRIDGE_WINDOWS"))
    {
        let (width, height) = match mode.as_str() {
            "small" => (800., 500.),
            "large" => (2560., 1440.),
            _ => (1200., 800.),
        };
        window = window
            .maximized(false)
            .inner_size(width, height)
            .on_document_title_changed(report);
    }
    window.build()?;
    #[cfg(feature = "bridge-offline")]
    if std::env::var_os("BOORU_BRIDGE_WINDOWS").is_some() {
        for label in ["settings", "viewer"] {
            WebviewWindowBuilder::new(app, label, tauri::WebviewUrl::App("index.html".into()))
                .on_document_title_changed(report)
                .title(label)
                .inner_size(1000., 700.)
                .disable_drag_drop_handler()
                .build()?;
        }
    }
    Ok(())
}

#[cfg(not(any(feature = "packaging-spike", feature = "gui-bench")))]
pub fn open_settings(app: &tauri::AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("settings") {
        window.unminimize()?;
        window.show()?;
        return window.set_focus();
    }
    let work = app
        .get_webview_window("main")
        .and_then(|main| main.current_monitor().ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten());
    let mut bounds = Geometry {
        width: 1000,
        height: 700,
        position: None,
        maximized: false,
    };
    if let Some(monitor) = &work {
        bounds.fit(&[WorkArea::from(monitor)]);
    }
    #[cfg(feature = "bridge-offline")]
    if std::env::var("BOORU_SETTINGS_REPORT").as_deref() == Ok("compact") {
        bounds.width = 800;
        bounds.height = 500;
    }
    WebviewWindowBuilder::new(app, "settings", tauri::WebviewUrl::App("index.html".into()))
        .title("boorur")
        .inner_size(bounds.width.into(), bounds.height.into())
        .min_inner_size(800., 500.)
        .disable_drag_drop_handler()
        .on_document_title_changed(|window, title| {
            #[cfg(feature = "bridge-offline")]
            if std::env::var_os("BOORU_SETTINGS_REPORT").is_some()
                && title.starts_with("BRIDGE_TEST ")
            {
                report(window, title);
                return;
            }
            let _ = window.set_title(&title);
        })
        .build()
        .map(|_| ())
}

pub fn record(window: &Window, event: &WindowEvent) {
    if window.label() != "main"
        || !matches!(
            event,
            WindowEvent::Moved(_)
                | WindowEvent::Resized(_)
                | WindowEvent::ScaleFactorChanged { .. }
                | WindowEvent::CloseRequested { .. }
        )
    {
        return;
    }
    let session = window.state::<Session>();
    let mut pending = session.pending.lock().unwrap();
    if let Some(task) = pending.take() {
        task.abort();
    }
    if matches!(event, WindowEvent::CloseRequested { .. }) {
        capture(window);
        let geometry = *session.geometry.lock().unwrap();
        if let Some(paths) = &session.paths
            && geometry.save(paths).is_err()
        {
            eprintln!("window-state: save failed");
        }
    } else {
        // On Wayland a resize to the maximized dimensions can precede GTK's
        // maximized flag. Sample settled window state once per burst of events.
        let window = window.clone();
        *pending = Some(tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let _ = window
                .app_handle()
                .clone()
                .run_on_main_thread(move || capture(&window));
        }));
    }
}

fn capture(window: &Window) {
    // Neither fullscreen nor minimized bounds should replace the last normal rectangle.
    if !matches!(window.is_fullscreen(), Ok(false)) || !matches!(window.is_minimized(), Ok(false)) {
        return;
    }
    let Ok(maximized) = window.is_maximized() else {
        return;
    };
    let session = window.state::<Session>();
    let mut geometry = session.geometry.lock().unwrap();
    geometry.maximized = maximized;
    if maximized {
        return;
    }
    let (Ok(scale), Ok(size)) = (window.scale_factor(), window.inner_size()) else {
        return;
    };
    let size = size.to_logical::<u32>(scale);
    if size.width >= 800 && size.height >= 500 {
        geometry.width = size.width;
        geometry.height = size.height;
        if session.track_position
            && let Ok(pos) = window.outer_position()
        {
            let pos = pos.to_logical::<i32>(scale);
            geometry.position = Some([pos.x, pos.y]);
        }
    }
}

#[cfg(feature = "bridge-offline")]
fn report(window: tauri::WebviewWindow, title: String) {
    if let Some(status) = title.strip_prefix("BRIDGE_TEST ")
        && status.len() < 128
        && status
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b" ._-".contains(&c))
    {
        eprintln!("BRIDGE_TEST {} {status}", window.label());
        if status == "CLOSE" {
            let _ = window.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NORMAL: Geometry = Geometry {
        width: 1100,
        height: 700,
        position: Some([1980, 40]),
        maximized: false,
    };
    const DESKTOP: WorkArea = WorkArea {
        x: 0,
        y: 0,
        width: 1920,
        height: 1050,
    };

    #[test]
    fn removed_monitor_restores_on_remaining_desktop() {
        let mut state = Geometry {
            maximized: true,
            ..NORMAL
        };
        let right = WorkArea { x: 1920, ..DESKTOP };
        state.fit(&[DESKTOP, right]);
        assert_eq!(state.position, NORMAL.position);
        state.fit(&[WorkArea {
            width: 1024,
            height: 640,
            ..DESKTOP
        }]);
        assert_eq!(state.position, None);
        assert_eq!((state.width, state.height), (1024, 640));
        assert!(state.maximized);
    }

    #[test]
    fn partial_window_is_clamped_on_negative_coordinate_monitor() {
        let mut state = Geometry {
            position: Some([-100, 800]),
            ..NORMAL
        };
        state.fit(&[
            DESKTOP,
            WorkArea {
                x: -1920,
                ..DESKTOP
            },
        ]);
        assert_eq!(state.position, Some([-1100, 350]));
        state.fit(&[]);
        assert_eq!(state.position, None);
    }

    #[test]
    fn saving_replaces_only_window_state_and_invalid_data_falls_back() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path().join("config"), dir.path(), dir.path());
        assert_eq!(Geometry::load(&paths), None);
        assert!(!paths.config_dir().exists());
        NORMAL.save(&paths).unwrap();
        fs::write(paths.config_file(), b"{}").unwrap();
        assert_eq!(Geometry::load(&paths), Some(NORMAL));
        let maximized = Geometry {
            maximized: true,
            ..NORMAL
        };
        maximized.save(&paths).unwrap();
        assert_eq!(Geometry::load(&paths), Some(maximized));
        assert_eq!(fs::read(paths.config_file()).unwrap(), b"{}");
        assert_eq!(fs::read_dir(paths.config_dir()).unwrap().count(), 2);
        for invalid in ["{", r#"{"width":799,"height":600,"maximized":false}"#] {
            fs::write(paths.window_state_file(), invalid).unwrap();
            assert_eq!(Geometry::load(&paths), None);
        }
    }
}
