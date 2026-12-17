#[cfg(feature = "gui-bench")]
mod bench;
#[cfg(feature = "gui-bench")]
pub use bench::run;
#[cfg(not(feature = "gui-bench"))]
mod window_state;

#[cfg(not(feature = "gui-bench"))]
pub fn run() -> tauri::Result<()> {
    tauri::Builder::default()
        .setup(window_state::open)
        .on_window_event(window_state::record)
        .run(tauri::generate_context!())
}
