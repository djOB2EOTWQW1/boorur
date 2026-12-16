#[cfg(target_os = "linux")]
fn scenario(name: &str) {
    let output = std::process::Command::new("python3")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/tui/scenarios.py"
        ))
        .args([env!("CARGO_BIN_EXE_booru-cli"), name])
        .output()
        .expect("Linux terminal scenarios require Python 3");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn online_terminal_reads_configuration_and_restores_terminal() {
    scenario("online");
}

#[cfg(all(target_os = "linux", feature = "offline"))]
#[test]
fn keyboard_search_visibility_and_ratings() {
    scenario("search");
}

#[cfg(all(target_os = "linux", feature = "offline"))]
#[test]
fn keyboard_queue_cancel_retry_metadata_and_exit() {
    scenario("queue");
}
