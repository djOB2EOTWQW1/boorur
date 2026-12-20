use booru_core::{
    SiteId,
    blacklist::{MAX_RULES, RuleId, Scope},
};
use booru_storage::{AppPaths, RuleStore, RulesError};
use std::fs;

fn setup() -> (tempfile::TempDir, AppPaths, RuleStore) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(tmp.path().join("cfg"), "data", "cache");
    let store = RuleStore::open(&paths).unwrap();
    assert!(!paths.config_dir().exists());
    (tmp, paths, store)
}

#[test]
fn list_text_and_restart_preserve_comments_states_and_identity() {
    let (_tmp, paths, mut store) = setup();
    let site = SiteId::new("one").unwrap();
    let local = Scope::Site(site.clone());
    let mut doc = store.draft();
    doc.set_text(
        Scope::Global,
        "# cats\r\ncat white\r\ndog\r\ncat AND white # again\r\n",
    )
    .unwrap();
    doc.set_text(local.clone(), "cat white").unwrap();
    assert_eq!(doc.duplicates(), [(RuleId(1), RuleId(3))]);
    doc.set_enabled(RuleId(1), false).unwrap();
    doc.exclude(RuleId(3), &site, true).unwrap();
    assert!(doc.exclude(RuleId(4), &site, true).is_err());
    doc.set_globals(&site, false);
    let text = "dog\n# cats\ncat AND white # again\ncat AND white\n";
    doc.set_text(Scope::Global, text).unwrap();
    store.save(doc).unwrap();
    let store = RuleStore::open(&paths).unwrap();
    let doc = store.draft();
    assert_eq!(doc.text(&Scope::Global), text);
    assert_eq!(doc.text(&local), "cat white");
    assert_eq!(
        doc.rules().iter().map(|r| r.id.0).collect::<Vec<_>>(),
        [2, 3, 1, 4]
    );
    assert!(!doc.rules()[2].enabled);
    assert!(doc.rules()[1].except.contains(&site));
    assert!(!doc.globals(&site));
    let mut other = setup().2.draft();
    other
        .set_text(Scope::Global, doc.text(&Scope::Global))
        .unwrap();
    assert_eq!(other.text(&Scope::Global), text);
    assert_eq!(other.duplicates().len(), 1);
}

#[test]
fn failed_import_stale_editor_and_corrupt_file_never_replace_rules() {
    let (_tmp, paths, mut store) = setup();
    let mut draft = store.draft();
    draft.set_text(Scope::Global, "cat").unwrap();
    let stale = draft.clone();
    store.save(draft).unwrap();
    let original = fs::read(paths.rules_file()).unwrap();
    let mut edit = store.draft();
    assert!(matches!(
        edit.set_text(Scope::Global, "dog\nbad OR"),
        Err(RulesError::Syntax { line: 2, .. })
    ));
    assert_eq!(edit.text(&Scope::Global), "cat");
    assert!(store.save(stale).is_err());
    assert_eq!(fs::read(paths.rules_file()).unwrap(), original);
    for bad in [b"broken".as_slice(), br#"{"version":2}"#] {
        fs::write(paths.rules_file(), bad).unwrap();
        assert!(RuleStore::open(&paths).is_err());
        assert!(store.save(edit.clone()).is_err());
        assert_eq!(fs::read(paths.rules_file()).unwrap(), bad);
        assert_eq!(store.draft().text(&Scope::Global), "cat");
    }
}

#[test]
fn rule_limit_is_per_document_including_disabled_entries() {
    let (_tmp, paths, mut store) = setup();
    let mut draft = store.draft();
    draft
        .set_text(Scope::Global, &"cat\n".repeat(MAX_RULES))
        .unwrap();
    draft.set_enabled(RuleId(1), false).unwrap();
    assert!(
        draft
            .set_text(Scope::Site(SiteId::new("s").unwrap()), "dog")
            .is_err()
    );
    store.save(draft).unwrap();
    let reopened = RuleStore::open(&paths).unwrap();
    assert_eq!(reopened.draft().rules().len(), MAX_RULES);
}

#[test]
fn failed_write_keeps_active_revision() {
    let (_tmp, paths, mut store) = setup();
    let mut draft = store.draft();
    draft.set_text(Scope::Global, "cat").unwrap();
    fs::write(paths.config_dir(), "occupied").unwrap();
    assert!(matches!(store.save(draft.clone()), Err(RulesError::Io(_))));
    assert!(store.current().rules().is_empty());
    fs::remove_file(paths.config_dir()).unwrap();
    store.save(draft).unwrap();
    assert_eq!(store.current().text(&Scope::Global), "cat");
}
