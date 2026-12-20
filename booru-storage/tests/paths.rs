#![cfg(target_os = "linux")]

use booru_storage::AppPaths;
use std::{env, fs, process::Command};

#[test]
fn linux_directories_follow_xdg_without_creating_files() {
    // Change the environment only in a child so other parallel tests keep their own paths.
    const MODE: &str = "BOORU_STORAGE_TEST_XDG_MODE";
    if let Some(mode) = env::var_os(MODE) {
        let paths = AppPaths::discover().unwrap();
        let home = env::current_dir().unwrap();
        let roots = if mode == "custom" {
            ["settings", "persistent", "temporary"]
        } else {
            [".config", ".local/share", ".cache"]
        };
        for (root, path) in
            roots
                .into_iter()
                .zip([paths.config_dir(), paths.data_dir(), paths.cache_dir()])
        {
            assert_eq!(path, home.join(root).join("boorur"));
        }
        assert_eq!(paths.config_file(), paths.config_dir().join("config.json"));
        assert_eq!(paths.gui_file(), paths.config_dir().join("gui.json"));
        assert_eq!(
            paths.window_state_file(),
            paths.config_dir().join("window-state.json")
        );
        assert_eq!(paths.downloads_dir(), paths.data_dir().join("downloads"));
        assert_eq!(paths.cache_file(), paths.cache_dir().join("cache.sqlite3"));
        assert_eq!(fs::read_dir(home).unwrap().count(), 0);
        return;
    }

    for mode in ["defaults", "custom"] {
        let home = tempfile::tempdir().unwrap();
        let mut child = Command::new(env::current_exe().unwrap());
        child
            .args([
                "--exact",
                "linux_directories_follow_xdg_without_creating_files",
            ])
            .current_dir(home.path())
            .env("HOME", home.path())
            .env(MODE, mode);
        for (name, root) in [
            ("XDG_CONFIG_HOME", "settings"),
            ("XDG_DATA_HOME", "persistent"),
            ("XDG_CACHE_HOME", "temporary"),
        ] {
            if mode == "custom" {
                child.env(name, home.path().join(root));
            } else {
                child.env_remove(name);
            }
        }
        let output = child.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}
