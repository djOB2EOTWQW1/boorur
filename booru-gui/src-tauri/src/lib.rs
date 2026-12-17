#[cfg(feature = "gui-bench")]
mod bench;
#[cfg(not(any(feature = "gui-bench", feature = "packaging-spike")))]
mod bridge;
#[cfg(feature = "gui-bench")]
pub use bench::run;
#[cfg(all(feature = "packaging-spike", not(feature = "gui-bench")))]
mod packaging;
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
