mod window_state;

pub fn run() -> tauri::Result<()> {
    tauri::Builder::default()
        .setup(window_state::open)
        .on_window_event(window_state::record)
        .run(tauri::generate_context!())
}
