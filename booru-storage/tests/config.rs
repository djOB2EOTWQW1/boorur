use booru_core::{Rating, RatingSelection};
use booru_storage::{AppConfig, AppPaths, ConfigError};
use serde_json::{Value, json};
use std::fs;
use tempfile::{TempDir, tempdir};

fn sandbox() -> (TempDir, AppPaths) {
    let root = tempdir().unwrap();
    let paths = AppPaths::new(
        root.path().join("settings"),
        root.path().join("data"),
        root.path().join("cache"),
    );
    (root, paths)
}

#[test]
fn first_load_uses_domain_defaults_without_writing() {
    let (root, paths) = sandbox();
    assert_eq!(
        AppConfig::load(&paths).unwrap().ratings,
        RatingSelection::Default
    );
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
}

#[test]
fn rating_modes_round_trip_through_the_same_config_file() {
    use Rating::*;
    let (_root, paths) = sandbox();
    for (ratings, document) in [
        (
            RatingSelection::Explicit([Safe, General, Sensitive, Questionable, Explicit].into()),
            json!({"ratings":["safe","general","sensitive","questionable","explicit"]}),
        ),
        (
            RatingSelection::Explicit([Safe, General].into()),
            json!({"ratings":["safe","general"]}),
        ),
        (
            RatingSelection::Explicit(Default::default()),
            json!({"ratings":[]}),
        ),
        (RatingSelection::Default, json!({})),
    ] {
        let config = AppConfig { ratings };
        config.save(&paths).unwrap();
        let bytes = fs::read(paths.config_file()).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), document);
        assert_eq!(AppConfig::load(&paths).unwrap(), config);
    }
    assert_eq!(fs::read_dir(paths.config_dir()).unwrap().count(), 1);
    assert!(!paths.data_dir().exists());
    assert!(!paths.cache_dir().exists());
}

#[test]
fn invalid_config_reports_its_path_and_preserves_input() {
    let (_root, paths) = sandbox();
    fs::create_dir(paths.config_dir()).unwrap();
    for invalid in [
        "",
        "{",
        "[]",
        "null",
        "{} trailing",
        r#"{"ratings":null}"#,
        r#"{"ratings":["unknown"]}"#,
        r#"{"ratings":"safe"}"#,
        r#"{"rating":[]}"#,
        r#"{"ratings":[],"ratings":["safe"]}"#,
    ] {
        fs::write(paths.config_file(), invalid).unwrap();
        let err = AppConfig::load(&paths).unwrap_err();
        assert!(
            matches!(err, ConfigError::Format { path, .. } if path == paths.config_file()),
            "{invalid:?}"
        );
        assert_eq!(fs::read_to_string(paths.config_file()).unwrap(), invalid);
    }
}

#[test]
fn io_errors_include_the_config_path_and_failed_save_cleans_up() {
    let (_root, paths) = sandbox();
    fs::create_dir_all(paths.config_file()).unwrap();
    let marker = paths.config_file().join("marker");
    fs::write(&marker, "keep").unwrap();
    let read = AppConfig::load(&paths).unwrap_err();
    let save = AppConfig::default().save(&paths).unwrap_err();
    for err in [read, save] {
        assert!(matches!(err, ConfigError::Io { path, .. } if path == paths.config_file()));
    }
    assert_eq!(fs::read_to_string(marker).unwrap(), "keep");
    assert_eq!(fs::read_dir(paths.config_dir()).unwrap().count(), 1);
}

#[test]
fn legacy_config_ignores_gui_settings_and_preserves_them_on_save() {
    let (_root, paths) = sandbox();
    fs::create_dir(paths.config_dir()).unwrap();
    let gui = br#"{"version":42,"preferences":{}}"#;
    fs::write(paths.gui_file(), gui).unwrap();
    for (input, expected) in [
        ("{}", RatingSelection::Default),
        (
            r#"{"ratings":[]}"#,
            RatingSelection::Explicit(Default::default()),
        ),
        (
            r#"{"ratings":["safe"]}"#,
            RatingSelection::Explicit([Rating::Safe].into()),
        ),
    ] {
        fs::write(paths.config_file(), input).unwrap();
        let config = AppConfig::load(&paths).unwrap();
        assert_eq!(config.ratings, expected);
        config.save(&paths).unwrap();
        assert_eq!(fs::read(paths.gui_file()).unwrap(), gui);
    }
}

#[test]
fn legacy_ratings_must_be_strings_even_for_known_names() {
    let (_root, paths) = sandbox();
    fs::create_dir(paths.config_dir()).unwrap();
    let input = r#"{"ratings":[{"explicit":null}]}"#;
    fs::write(paths.config_file(), input).unwrap();
    assert!(matches!(
        AppConfig::load(&paths),
        Err(ConfigError::Format { .. })
    ));
    assert_eq!(fs::read_to_string(paths.config_file()).unwrap(), input);
}
