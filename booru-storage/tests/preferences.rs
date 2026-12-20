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
        r#"{"version":1,"preferences":{"ratings":null}}"#,
        r#"{"version":1,"preferences":{"ratings":{"danbooru":null}}}"#,
        r#"{"version":1,"preferences":{"ratings":{"a b":[]}}}"#,
        r#"{"version":1,"preferences":{"ratings":{"danbooru":["bad"]}}}"#,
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
