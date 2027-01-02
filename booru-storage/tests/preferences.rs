use booru_core::{
    Rating::{self, *},
    RatingSelection, SiteId,
};
use booru_storage::{
    AppPaths, Density, HistoryPolicy, Language, PreferenceError, PreferenceStore, Startup, Theme,
};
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

fn site(key: &str) -> SiteId {
    SiteId::new(key).unwrap()
}
const YANDE: &[Rating] = &[Safe, Questionable, Explicit];
const OTHER: &[Rating] = &[General, Sensitive, Questionable, Explicit];

#[test]
fn first_run_requires_welcome_without_creating_any_files() {
    let (root, paths) = sandbox();
    let store = PreferenceStore::open(&paths).unwrap();
    let snapshot = store.snapshot();
    let prefs = &snapshot.preferences;
    assert_eq!(snapshot.revision, 0);
    assert_eq!(prefs.language, Language::English);
    assert_eq!(prefs.default_site, site("yande.re"));
    assert_eq!(prefs.startup, Startup::FreshFeed);
    assert_eq!(prefs.theme, Theme::A1);
    assert_eq!(prefs.density, Density::Medium);
    assert_eq!(prefs.history, HistoryPolicy::Session);
    assert!(!prefs.welcome_completed);
    assert_eq!(
        snapshot.ratings(&site("yande.re"), YANDE),
        RatingSelection::Explicit([Safe].into())
    );
    assert_eq!(
        snapshot.ratings(&site("gelbooru"), OTHER),
        RatingSelection::Explicit([General].into())
    );
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
}

#[test]
fn inheritance_keeps_legacy_restrictions_until_the_site_is_edited() {
    let (_root, paths) = sandbox();
    fs::create_dir(paths.config_dir()).unwrap();
    for (legacy, yande, other) in [
        ("{}", vec![Safe], vec![General]),
        (r#"{"ratings":[]}"#, vec![], vec![]),
        (r#"{"ratings":["safe"]}"#, vec![Safe], vec![]),
        (
            r#"{"ratings":["general","questionable"]}"#,
            vec![Questionable],
            vec![General, Questionable],
        ),
    ] {
        fs::write(paths.config_file(), legacy).unwrap();
        let snapshot = PreferenceStore::open(&paths).unwrap().snapshot();
        assert!(!snapshot.preferences.welcome_completed);
        assert_eq!(
            snapshot.ratings(&site("yande.re"), YANDE),
            RatingSelection::Explicit(yande.into_iter().collect())
        );
        for key in ["danbooru", "gelbooru"] {
            assert_eq!(
                snapshot.ratings(&site(key), OTHER),
                RatingSelection::Explicit(other.iter().copied().collect())
            );
        }
        assert_eq!(fs::read_to_string(paths.config_file()).unwrap(), legacy);
        assert!(!paths.gui_file().exists());
    }
}

#[test]
fn invalid_legacy_profile_cannot_fall_back_to_defaults() {
    let (_root, paths) = sandbox();
    fs::create_dir(paths.config_dir()).unwrap();
    for invalid in ["{", r#"{"ratings":null}"#, r#"{"unknown":0}"#] {
        fs::write(paths.config_file(), invalid).unwrap();
        assert!(matches!(
            PreferenceStore::open(&paths),
            Err(PreferenceError::Legacy(_))
        ));
        assert_eq!(fs::read_to_string(paths.config_file()).unwrap(), invalid);
        assert!(!paths.gui_file().exists());
    }
}

#[test]
fn read_v1_site_overrides_without_changing_other_sites() {
    let (_root, paths) = sandbox();
    fs::create_dir(paths.config_dir()).unwrap();
    fs::write(paths.gui_file(), r#"{"version":1,"preferences":{"theme":"B1","ratings":{"yande.re":[],"danbooru":["sensitive"]}}}"#).unwrap();
    let snapshot = PreferenceStore::open(&paths).unwrap().snapshot();
    assert_eq!(snapshot.preferences.theme, Theme::B1);
    assert_eq!(
        snapshot.ratings(&site("yande.re"), YANDE),
        RatingSelection::Explicit(Default::default())
    );
    assert_eq!(
        snapshot.ratings(&site("danbooru"), OTHER),
        RatingSelection::Explicit([Sensitive].into())
    );
    assert_eq!(
        snapshot.ratings(&site("gelbooru"), OTHER),
        RatingSelection::Explicit([General].into())
    );
}

#[test]
fn malformed_and_future_documents_are_preserved_and_block_startup() {
    let (_root, paths) = sandbox();
    fs::create_dir(paths.config_dir()).unwrap();
    for invalid in [
        "{",
        "{}",
        "[1,{}]",
        r#"{"version":1,"preferences":[]}"#,
        r#"{"version":1,"preferences":{},"unknown":0}"#,
        r#"{"version":1,"preferences":{"theme":"A2"}}"#,
        r#"{"version":1,"preferences":{"default_site":"a/b"}}"#,
        r#"{"version":1,"preferences":{"unknown":true}}"#,
        r#"{"version":1,"preferences":{"downloads":[]}}"#,
        r#"{"version":1,"preferences":{"ratings":null}}"#,
        r#"{"version":1,"preferences":{"ratings":{"danbooru":null}}}"#,
        r#"{"version":1,"preferences":{"ratings":{"a b":[]}}}"#,
        r#"{"version":1,"preferences":{"ratings":{"danbooru":["bad"]}}}"#,
        r#"{"version":1,"preferences":{"ratings":{"danbooru":[{"explicit":null}]}}}"#,
        r#"{"version":1,"preferences":{"theme":{"B1":null}}}"#,
        r#"{"version":1,"preferences":{"ratings":{"danbooru":[],"danbooru":["general"]}}}"#,
    ] {
        fs::write(paths.gui_file(), invalid).unwrap();
        assert!(
            matches!(
                PreferenceStore::open(&paths),
                Err(PreferenceError::Format(_))
            ),
            "{invalid}"
        );
        assert_eq!(fs::read_to_string(paths.gui_file()).unwrap(), invalid);
    }
    let future = r#"{"version":2,"new_field":true}"#;
    fs::write(paths.gui_file(), future).unwrap();
    assert!(matches!(
        PreferenceStore::open(&paths),
        Err(PreferenceError::UnsupportedVersion(2))
    ));
    assert_eq!(fs::read_to_string(paths.gui_file()).unwrap(), future);
}

#[test]
fn one_edit_persists_only_the_override_and_survives_reopening() {
    for legacy in [None, Some(r#"{"ratings":[]}"#)] {
        let (_root, paths) = sandbox();
        if let Some(old) = legacy {
            fs::create_dir(paths.config_dir()).unwrap();
            fs::write(paths.config_file(), old).unwrap();
            fs::write(paths.window_state_file(), "untouched").unwrap();
        }
        let mut store = PreferenceStore::open(&paths).unwrap();
        let initial = store.snapshot();
        let danbooru = site("danbooru");
        let updated = store
            .apply(initial.revision, |prefs| {
                prefs.welcome_completed = true;
                prefs.default_site = danbooru.clone();
                prefs.theme = Theme::B1;
                prefs.set_ratings(&danbooru, Some([General, Sensitive].into()));
            })
            .unwrap();
        assert_eq!(updated.revision, 1);
        assert_eq!(store.snapshot(), updated);
        let doc: serde_json::Value =
            serde_json::from_slice(&fs::read(paths.gui_file()).unwrap()).unwrap();
        assert_eq!(doc["version"], 1);
        assert_eq!(
            doc["preferences"]["ratings"],
            serde_json::json!({"danbooru":["general","sensitive"]})
        );
        assert_eq!(
            fs::read_to_string(paths.config_file()).ok().as_deref(),
            legacy
        );
        assert_eq!(
            fs::read_to_string(paths.window_state_file())
                .ok()
                .as_deref(),
            legacy.map(|_| "untouched")
        );
        assert!(!paths.data_dir().exists() && !paths.cache_dir().exists());
        let mut reopened = PreferenceStore::open(&paths).unwrap();
        let loaded = reopened.snapshot();
        assert_eq!(loaded.preferences, updated.preferences);
        assert_eq!(
            loaded.ratings(&danbooru, OTHER),
            RatingSelection::Explicit([General, Sensitive].into())
        );
        let gelbooru = site("gelbooru");
        assert_eq!(
            loaded.ratings(&gelbooru, OTHER),
            initial.ratings(&gelbooru, OTHER)
        );
        let blocked = reopened
            .apply(loaded.revision, |p| {
                p.set_ratings(&danbooru, Some(Default::default()))
            })
            .unwrap();
        assert_eq!(
            PreferenceStore::open(&paths)
                .unwrap()
                .snapshot()
                .ratings(&danbooru, OTHER),
            RatingSelection::Explicit(Default::default())
        );
        let reset = reopened
            .apply(blocked.revision, |p| p.set_ratings(&danbooru, None))
            .unwrap();
        assert_eq!(
            reset.ratings(&danbooru, OTHER),
            initial.ratings(&danbooru, OTHER)
        );
    }
}

#[test]
fn second_window_cannot_overwrite_a_committed_revision() {
    let (_root, paths) = sandbox();
    let mut store = PreferenceStore::open(&paths).unwrap();
    let mut listener = store.subscribe();
    let old = store.snapshot();
    let saved = store.apply(old.revision, |p| p.theme = Theme::B1).unwrap();
    assert!(listener.has_changed().unwrap());
    assert_eq!(*listener.borrow_and_update(), saved);
    let bytes = fs::read(paths.gui_file()).unwrap();
    assert!(matches!(
        store.apply(old.revision, |p| p.welcome_completed = true),
        Err(PreferenceError::Conflict)
    ));
    assert_eq!(fs::read(paths.gui_file()).unwrap(), bytes);
    assert_eq!(store.snapshot(), saved);
    assert!(!listener.has_changed().unwrap());
}

#[test]
fn external_changes_and_future_versions_are_not_overwritten() {
    let (_root, paths) = sandbox();
    let mut store = PreferenceStore::open(&paths).unwrap();
    let listener = store.subscribe();
    let old = store.snapshot();
    fs::create_dir(paths.config_dir()).unwrap();
    for document in [
        r#"{"version":1,"preferences":{"theme":"B1"}}"#,
        r#"{"version":9}"#,
        "{",
    ] {
        fs::write(paths.gui_file(), document).unwrap();
        assert!(
            store
                .apply(old.revision, |p| p.welcome_completed = true)
                .is_err()
        );
        assert_eq!(fs::read_to_string(paths.gui_file()).unwrap(), document);
    }
    fs::remove_file(paths.gui_file()).unwrap();
    fs::write(paths.config_file(), r#"{"ratings":[]}"#).unwrap();
    assert!(matches!(
        store.apply(old.revision, |p| p.welcome_completed = true),
        Err(PreferenceError::Conflict)
    ));
    assert!(!paths.gui_file().exists());
    assert_eq!(store.snapshot(), old);
    assert!(!listener.has_changed().unwrap());
}

#[cfg(target_os = "linux")]
#[test]
fn failed_write_keeps_previous_file_snapshot_and_revision() {
    // Limit only the child process. The temporary file can be created but cannot be written.
    const CHILD: &str = "BOORU_GUI_LIMITED_WRITE";
    if let Some(dir) = std::env::var_os(CHILD) {
        let paths = AppPaths::new(dir, "unused", "unused");
        let mut store = PreferenceStore::open(&paths).unwrap();
        let listener = store.subscribe();
        let before = store.snapshot();
        assert!(matches!(
            store.apply(before.revision, |p| p.welcome_completed = true),
            Err(PreferenceError::Io(_))
        ));
        assert_eq!(store.snapshot(), before);
        assert!(!listener.has_changed().unwrap());
        return;
    }
    let (_root, paths) = sandbox();
    let mut store = PreferenceStore::open(&paths).unwrap();
    store.apply(0, |p| p.theme = Theme::B1).unwrap();
    let original = fs::read(paths.gui_file()).unwrap();
    let output = std::process::Command::new("sh")
        .args(["-c", r#"trap '' XFSZ && ulimit -f 0 && exec "$1" --exact failed_write_keeps_previous_file_snapshot_and_revision"#,"sh"])
        .arg(std::env::current_exe().unwrap())
        .env(CHILD, paths.config_dir())
        .output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("1 passed;"),
        "{output:?}"
    );
    assert_eq!(fs::read(paths.gui_file()).unwrap(), original);
    assert_eq!(fs::read_dir(paths.config_dir()).unwrap().count(), 1);
}

#[test]
fn export_is_an_allowlist_independent_of_the_profile_document() {
    let (_root, paths) = sandbox();
    let mut store = PreferenceStore::open(&paths).unwrap();
    let saved = store
        .apply(0, |p| {
            p.welcome_completed = true;
            p.default_site = site("gelbooru");
            p.set_ratings(&site("gelbooru"), Some([General].into()));
            p.theme = Theme::B1;
            p.history = HistoryPolicy::Never;
            p.startup = Startup::Empty;
        })
        .unwrap();
    let export: serde_json::Value = serde_json::from_slice(&saved.export().unwrap()).unwrap();
    assert_eq!(
        export,
        serde_json::json!({
            "version":1, "language":"en", "theme":"B1", "density":"medium",
            "startup":"empty", "history_policy":"never"
        })
    );
}

#[cfg(unix)]
#[test]
fn dangling_links_must_not_reset_or_replace_a_profile() {
    use std::os::unix::fs::symlink;
    let (_root, paths) = sandbox();
    fs::create_dir(paths.config_dir()).unwrap();
    for file in [paths.config_file(), paths.gui_file()] {
        let mut store = PreferenceStore::open(&paths).unwrap();
        symlink("missing.json", &file).unwrap();
        assert!(PreferenceStore::open(&paths).is_err(), "{file:?}");
        assert!(store.apply(0, |p| p.welcome_completed = true).is_err());
        assert!(file.is_symlink());
        fs::remove_file(file).unwrap();
    }
}

#[test]
fn unload_settings_round_trip_and_can_be_disabled_independently() {
    let (_root, p) = sandbox();
    let mut store = PreferenceStore::open(&p).unwrap();
    assert_eq!(
        store.snapshot().preferences.unload_policy(),
        booru_core::UnloadPolicy::default()
    );
    store
        .apply(0, |prefs| {
            prefs.unload_minutes = None;
            prefs.unload_memory_bytes = std::num::NonZeroU64::new(700);
        })
        .unwrap();
    let policy = PreferenceStore::open(&p)
        .unwrap()
        .snapshot()
        .preferences
        .unload_policy();
    assert_eq!(policy.idle, None);
    assert_eq!(policy.memory_bytes, Some(700));
    store
        .apply(1, |prefs| {
            prefs.unload_minutes = std::num::NonZeroU32::new(23);
            prefs.unload_memory_bytes = None;
        })
        .unwrap();
    let policy = PreferenceStore::open(&p)
        .unwrap()
        .snapshot()
        .preferences
        .unload_policy();
    assert_eq!(policy.idle, Some(std::time::Duration::from_secs(1380)));
    assert_eq!(policy.memory_bytes, None);
}

#[test]
fn download_settings_read_old_v1_and_round_trip_custom_template() {
    use booru_core::DownloadQuality;
    use booru_storage::DownloadPreferences;
    let (root, paths) = sandbox();
    fs::create_dir(paths.config_dir()).unwrap();
    fs::write(
        paths.gui_file(),
        r#"{"version":1,"preferences":{"theme":"B1"}}"#,
    )
    .unwrap();
    let mut store = PreferenceStore::open(&paths).unwrap();
    assert_eq!(
        store.snapshot().preferences.downloads,
        DownloadPreferences::default()
    );
    let custom = DownloadPreferences::new(
        Some(root.path().to_owned()),
        DownloadQuality::Sample,
        vec!["{date}".into(), "{site}".into(), "{query}".into()],
        "art-{id}".into(),
    )
    .unwrap();
    store
        .apply(0, |prefs| prefs.downloads = custom.clone())
        .unwrap();
    assert_eq!(
        PreferenceStore::open(&paths)
            .unwrap()
            .snapshot()
            .preferences
            .downloads,
        custom
    );
    assert!(
        !String::from_utf8(store.snapshot().export().unwrap())
            .unwrap()
            .contains(root.path().to_str().unwrap())
    );
    fs::write(
        paths.gui_file(),
        r#"{"version":1,"preferences":{"downloads":{"folders":[".."]}}}"#,
    )
    .unwrap();
    assert!(matches!(
        PreferenceStore::open(&paths),
        Err(PreferenceError::Format(_))
    ));
}

#[cfg(target_os = "linux")]
#[test]
fn system_download_root_uses_relocated_xdg_pictures() {
    use booru_core::{Post, PostId};
    use booru_storage::{DownloadPreferences, local_download_date};
    use std::process::Command;

    if let Some(expected) = std::env::var_os("BOORUR_TEST_PICTURES") {
        let options = DownloadPreferences::default().options(None).unwrap();
        let post = Post::new(
            PostId {
                site: site("gelbooru"),
                number: 5510179,
            },
            vec![],
            General,
            None,
            Some("https://cdn/file.png".into()),
        );
        let date = local_download_date().unwrap();
        let preview = options.preview(&post, None, Some(date)).unwrap();
        assert_eq!(
            preview.path,
            std::path::PathBuf::from(expected).join("boorur/gelbooru/5510179.png")
        );
        assert!(!preview.path.parent().unwrap().exists());
        return;
    }
    let root = tempdir().unwrap();
    let relocated = root.path().join("Изображения");
    fs::create_dir(&relocated).unwrap();
    fs::write(
        root.path().join("user-dirs.dirs"),
        format!("XDG_PICTURES_DIR=\"{}\"\n", relocated.display()),
    )
    .unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "system_download_root_uses_relocated_xdg_pictures",
        ])
        .env("XDG_CONFIG_HOME", root.path())
        .env("BOORUR_TEST_PICTURES", relocated)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn appearance_fields_default_on_older_profiles_and_round_trip() {
    let (_root, paths) = sandbox();
    fs::create_dir(paths.config_dir()).unwrap();
    fs::write(
        paths.gui_file(),
        r#"{"version":1,"preferences":{"theme":"B1","welcome_completed":true}}"#,
    )
    .unwrap();
    let mut store = PreferenceStore::open(&paths).unwrap();
    store.apply(0, |_| {}).unwrap();
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(paths.gui_file()).unwrap()).unwrap();
    assert_eq!(saved["preferences"]["interface_scale"], 100);
    assert_eq!(saved["preferences"]["color_transitions"], true);

    fs::write(
        paths.gui_file(),
        r#"{"version":1,"preferences":{"interface_scale":125,"color_transitions":false}}"#,
    )
    .unwrap();
    let mut store = PreferenceStore::open(&paths).unwrap();
    store.apply(0, |_| {}).unwrap();
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(paths.gui_file()).unwrap()).unwrap();
    assert_eq!(saved["preferences"]["interface_scale"], 125);
    assert_eq!(saved["preferences"]["color_transitions"], false);

    fs::write(
        paths.gui_file(),
        r#"{"version":1,"preferences":{"interface_scale":0}}"#,
    )
    .unwrap();
    assert!(PreferenceStore::open(&paths).is_err());
}

#[test]
fn refresh_loads_external_edits_without_overwriting_them_or_reusing_revisions() {
    let (_root, paths) = sandbox();
    let mut store = PreferenceStore::open(&paths).unwrap();
    let mut other = PreferenceStore::open(&paths).unwrap();
    store.apply(0, |p| p.welcome_completed = true).unwrap();
    other.refresh().unwrap();
    other.apply(1, |p| p.theme = Theme::B1).unwrap();
    assert!(matches!(
        store.apply(1, |_| {}),
        Err(PreferenceError::Conflict)
    ));
    let snapshot = store.refresh().unwrap();
    assert_eq!(snapshot.revision, 2);
    assert_eq!(snapshot.preferences.theme, Theme::B1);
    assert!(snapshot.preferences.welcome_completed);
    assert_eq!(store.refresh().unwrap().revision, 2);
    assert!(matches!(
        store.apply(1, |_| {}),
        Err(PreferenceError::Conflict)
    ));
}
#[test]
fn automatic_bookmark_download_is_opt_in() {
    let (_root, p) = sandbox();
    let mut store = PreferenceStore::open(&p).unwrap();
    assert!(!store.snapshot().preferences.bookmark_original);
    store.apply(0, |p| p.bookmark_original = true).unwrap();
    assert!(
        PreferenceStore::open(&p)
            .unwrap()
            .snapshot()
            .preferences
            .bookmark_original
    );
}
#[test]
fn viewer_preferences_are_optional_and_revisioned() {
    let (_root, paths) = sandbox();
    let mut store = PreferenceStore::open(&paths).unwrap();
    let mut p = store.snapshot().preferences.clone();
    assert!(serde_json::to_value(&p).unwrap().get("viewer").is_none());
    p.viewer.pin = true;
    p.viewer.swap = true;
    p.viewer.quality = booru_storage::ViewerMode::SampleFirst;
    store.apply(0, |next| *next = p.clone()).unwrap();
    assert!(store.apply(0, |next| *next = p.clone()).is_err());
    assert_eq!(
        PreferenceStore::open(&paths)
            .unwrap()
            .snapshot()
            .preferences
            .viewer,
        p.viewer
    );
}
#[test]
fn playback_defaults_limits_and_roundtrip() {
    let (_root, paths) = sandbox();
    let mut store = PreferenceStore::open(&paths).unwrap();
    let p = store.snapshot().preferences.clone();
    assert!(serde_json::to_value(&p).unwrap().get("playback").is_none());
    assert!(p.playback.mute && p.playback.repeat && p.playback.video == [false, true, true]);
    for (volume, cache) in [(101, 8), (100, 0), (0, 9)] {
        let mut value = serde_json::to_value(p.playback).unwrap();
        value["volume"] = volume.into();
        value["cache"] = cache.into();
        assert!(serde_json::from_value::<booru_storage::PlaybackPreferences>(value).is_err());
    }
    store.apply(0, |p| p.playback.animation[0] = true).unwrap();
    assert!(
        PreferenceStore::open(&paths)
            .unwrap()
            .snapshot()
            .preferences
            .playback
            .animation[0]
    );
}

#[test]
fn personalization_roundtrip_and_rejection_are_atomic() {
    let (_root, paths) = sandbox();
    let mut store = PreferenceStore::open(&paths).unwrap();
    let p = &mut store.snapshot().preferences.personalization;
    assert_eq!(p.version, 2);
    p.profiles[0].bindings.insert("feed.next".into(), vec![]);
    store.apply(0, |v| v.personalization = p.clone()).unwrap();
    let saved = PreferenceStore::open(&paths)
        .unwrap()
        .snapshot()
        .preferences;
    assert_eq!(&saved.personalization, p);
    for (id, key) in [
        ("bad", "k"),
        ("feed.next", "F11"),
        ("viewer.exit", "Tab"),
        ("feed.next", "MiddleClick"),
        ("feed.next", "Ctrl+Ctrl+x"),
    ] {
        assert!(
            store
                .apply(1, |v| {
                    v.personalization.profiles[0]
                        .bindings
                        .insert(id.into(), vec![key.into()]);
                })
                .is_err()
        );
    }
    assert!(store.apply(1, |v| v.personalization.version = 3).is_err());
    assert_eq!(store.snapshot().preferences, saved);
}

#[test]
fn personalization_preserves_a_route_back_to_settings() {
    let (_dir, paths) = sandbox();
    let mut store = PreferenceStore::open(&paths).unwrap();
    let enabled = store
        .apply(0, |p| {
            p.personalization.profiles[0]
                .bindings
                .insert("viewer.exit".into(), vec![]);
        })
        .unwrap();
    assert!(
        store
            .apply(1, |p| {
                p.personalization.profiles[0]
                    .bindings
                    .insert("viewer.menu".into(), vec![]);
            })
            .is_err()
    );
    for (group, items) in [
        ("toolbar", vec!["search"]),
        ("image", vec!["download"]),
        ("post", vec!["save", "save"]),
    ] {
        assert!(
            store
                .apply(1, |p| {
                    p.personalization
                        .layout
                        .insert(group.into(), items.into_iter().map(String::from).collect());
                })
                .is_err()
        );
    }
    assert_eq!(store.snapshot(), enabled);
}
#[test]
fn live_inventory_and_cache_limits() {
    let (_root, defaults) = sandbox();
    let paths = booru_storage::open_profile(&defaults).unwrap();
    let mut store = PreferenceStore::open(&paths).unwrap();
    let before = store.snapshot();
    assert_eq!(
        before.preferences.cache.policy().max_bytes,
        256 * 1024 * 1024
    );
    store
        .apply(before.revision, |p| p.cache.days = 3.try_into().unwrap())
        .unwrap();
    let p = PreferenceStore::open(&paths)
        .unwrap()
        .snapshot()
        .preferences;
    assert_eq!(p.cache.policy().thumbnail_ttl.as_secs(), 259200);
    assert!(booru_storage::inventory(&paths).is_ok());
    assert!(booru_storage::Maintenance::open(&defaults).is_err());
}

#[test]
fn language_round_trips_in_existing_preferences_and_export() {
    let (_root, paths) = sandbox();
    fs::create_dir(paths.config_dir()).unwrap();
    fs::write(
        paths.gui_file(),
        r#"{"version":1,"preferences":{"theme":"B1","welcome_completed":true}}"#,
    )
    .unwrap();

    let mut store = PreferenceStore::open(&paths).unwrap();
    let before = store.snapshot();
    assert_eq!(before.preferences.language, Language::English);
    let saved = store
        .apply(before.revision, |prefs| prefs.language = Language::Russian)
        .unwrap();
    let reopened = PreferenceStore::open(&paths).unwrap().snapshot();
    assert_eq!(reopened.preferences.language, Language::Russian);
    assert_eq!(reopened.preferences.theme, Theme::B1);
    assert!(reopened.preferences.welcome_completed);
    let exported: serde_json::Value = serde_json::from_slice(&saved.export().unwrap()).unwrap();
    assert_eq!(exported["language"], "ru");
}

#[test]
fn old_toolbar_and_tab_bindings_migrate_once() {
    let (_root, paths) = sandbox();
    std::fs::create_dir_all(paths.gui_file().parent().unwrap()).unwrap();
    let old = serde_json::json!({"version":1,"preferences":{"personalization":{
        "version":1,"active":0,"selected":null,"themes":[],
        "profiles":[{"name":"old","bindings":{"tab.private":["Ctrl+Shift+n"],"tab.ordinary":[],"feed.next":[]}}],
        "layout":{"toolbar":["library","hidden","settings"],"tabs":["private","ordinary","new","close"]}
    }}});
    std::fs::write(paths.gui_file(), old.to_string()).unwrap();
    let mut store = PreferenceStore::open(&paths).unwrap();
    let p = store.snapshot().preferences.personalization;
    assert_eq!(
        p.layout["toolbar"],
        ["library", "media", "hidden", "settings"]
    );
    assert_eq!(p.layout["tabs"], ["new", "close"]);
    assert_eq!(p.profiles[0].bindings.len(), 1);
    assert!(p.profiles[0].bindings.contains_key("feed.next"));
    store
        .apply(0, |v| {
            v.personalization
                .layout
                .get_mut("toolbar")
                .unwrap()
                .retain(|id| id != "media")
        })
        .unwrap();
    assert_eq!(
        PreferenceStore::open(&paths)
            .unwrap()
            .snapshot()
            .preferences
            .personalization
            .layout["toolbar"],
        ["library", "hidden", "settings"]
    );
}
