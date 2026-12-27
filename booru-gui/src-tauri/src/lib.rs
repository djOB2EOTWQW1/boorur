#[cfg(all(
    feature = "gui-bench",
    not(all(feature = "media-probe", target_os = "linux"))
))]
mod bench;
#[cfg(not(any(feature = "gui-bench", feature = "packaging-spike")))]
mod bridge;
#[cfg(not(any(feature = "gui-bench", feature = "packaging-spike")))]
mod memory;
#[cfg(all(
    feature = "gui-bench",
    not(all(feature = "media-probe", target_os = "linux"))
))]
pub use bench::run;
#[cfg(all(feature = "media-probe", target_os = "linux"))]
mod media_probe;
#[cfg(all(feature = "packaging-spike", not(feature = "gui-bench")))]
mod packaging;
#[cfg(all(feature = "media-probe", target_os = "linux"))]
pub use media_probe::run;
#[cfg(not(all(feature = "media-probe", target_os = "linux")))]
mod window_state;

#[cfg(not(feature = "gui-bench"))]
pub fn run() -> tauri::Result<()> {
    let builder = tauri::Builder::default();
    #[cfg(not(feature = "packaging-spike"))]
    let builder = bridge::install(builder);
    #[cfg(feature = "packaging-spike")]
    let builder = builder.invoke_handler(tauri::generate_handler![packaging::packaging_ratings]);
    builder
        .setup(window_state::open)
        .on_window_event(window_state::record)
        .run(tauri::generate_context!())
}

#[cfg(not(any(feature = "gui-bench", feature = "packaging-spike")))]
mod diagnostics;
#[cfg(all(
    target_os = "linux",
    not(any(feature = "gui-bench", feature = "packaging-spike"))
))]
mod playback;
#[cfg(all(
    target_os = "linux",
    not(any(feature = "gui-bench", feature = "packaging-spike"))
))]
mod viewer_surface;
