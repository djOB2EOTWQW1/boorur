#[cfg(windows)]
mod windows;

pub async fn sample(_window: &tauri::WebviewWindow) -> Option<u64> {
    #[cfg(windows)]
    return windows::sample(_window).await;

    #[cfg(not(windows))]
    tokio::task::spawn_blocking(pss).await.ok().flatten()
}

#[cfg(windows)]
pub use windows::supported;

#[cfg(target_os = "linux")]
pub fn pss() -> Option<u64> {
    use std::{collections::HashSet, fs};
    let root = std::process::id();
    let mut pending = vec![root];
    let mut seen = HashSet::new();
    let mut total = 0u64;
    while let Some(pid) = pending.pop() {
        if !seen.insert(pid) {
            continue;
        }
        let dir = format!("/proc/{pid}");
        for task in fs::read_dir(format!("{dir}/task")).ok()? {
            let children = fs::read_to_string(task.ok()?.path().join("children")).ok()?;
            for child in children.split_whitespace() {
                pending.push(child.parse().ok()?);
            }
        }
        if pid != root
            && !fs::read_to_string(format!("{dir}/comm"))
                .ok()?
                .starts_with("WebKit")
        {
            continue;
        }
        let data = fs::read_to_string(format!("{dir}/smaps_rollup")).ok()?;
        total += data
            .lines()
            .find_map(|line| line.strip_prefix("Pss:"))?
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()?;
    }
    total.checked_mul(1024)
}
#[cfg(not(target_os = "linux"))]
pub fn pss() -> Option<u64> {
    None
}
