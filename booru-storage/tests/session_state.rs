#[path = "support/catalog.rs"]
mod catalog;
use booru_core::{blacklist::ActiveRules, *};
use booru_storage::{SessionState, Startup::*};
use catalog::*;
use std::num::NonZeroU32;

fn activate(app: &mut AppFacade, id: SessionId) -> &mut TabSession {
    let c = Catalog::new();
    app.activate_session(
        id,
        AccountScope::Anonymous,
        ActiveRules::new(c.site_id().clone(), true, &[]),
        NonZeroU32::MIN,
        |_| Ok(c),
    )
    .unwrap()
}

async fn loaded(app: &mut AppFacade, private: bool) -> (SessionId, visibility::VisiblePost) {
    let site = SiteId::new("one").unwrap();
    let q = SearchQuery::new(vec![Tag::new("skyline").unwrap()]);
    let id = if private {
        app.create_private_session(site, q)
    } else {
        app.create_session(site, q)
    };
    let s = activate(app, id);
    let page = s.request_filtered().unwrap().await;
    s.finish_filtered(page).unwrap();
    let p = s.feed().visible().next().unwrap();
    s.set_focus(Some(&p)).unwrap();
    s.view.offset = 42;
    s.view.anchor = Some(p.post().id.clone());
    s.view.panel_open = true;
    s.reveal_filtered(true);
    (id, p)
}

#[tokio::test]
async fn unload_and_restart_reissue_permissions_and_check_policy() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let state = SessionState::new(&paths);
    let mut a = app(&paths, &Media::new());
    let (id, old) = loaded(&mut a, false).await;
    let (private, _) = loaded(&mut a, true).await;
    assert!(state.unload(&mut a, id).unwrap());
    assert!(!state.unload(&mut a, id).unwrap());
    assert!(a.session_enqueue(id, &old).is_err());
    state.save(&a, &[private, id], RestoreSession).unwrap();
    let s = activate(&mut a, id);
    assert!(s.feed().temporary());
    assert!(s.feed().resolve(&old).is_none());
    assert_eq!(s.selected_post(), Some(&old.post().id));
    assert!(s.request_filtered().is_none());
    let mut b = app(&paths, &Media::new());
    let ids = state
        .restore(&mut b, RestoreSession, |_| Some(RatingSelection::Default))
        .unwrap();
    assert_eq!(ids.len(), 1);
    let s = activate(&mut b, ids[0]);
    assert_eq!(s.view.offset, 42);
    assert!(s.view.panel_open);
    assert!(!s.feed().temporary());
    assert_eq!(s.feed().visible().next().unwrap().post(), old.post());
    assert!(s.feed().resolve(&old).is_none());
    let ids = state
        .restore(&mut b, RestoreSession, |_| {
            Some(RatingSelection::Explicit(Default::default()))
        })
        .unwrap();
    assert_eq!(activate(&mut b, ids[0]).feed().visible().count(), 0);
    state.save(&a, &[id], FreshFeed).unwrap();
    assert!(!paths.session_file().exists());
}
#[tokio::test]
async fn damaged_feed_keeps_only_validated_draft() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let state = SessionState::new(&paths);
    let mut a = app(&paths, &Media::new());
    let (id, _) = loaded(&mut a, false).await;
    state.save(&a, &[id], RestoreSession).unwrap();
    let path = paths.session_file();
    let mut doc: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    doc["tabs"][0]["feed"] = serde_json::json!({"broken":true});
    std::fs::write(&path, doc.to_string()).unwrap();
    let ids = state
        .restore(&mut a, RestoreSession, |_| Some(RatingSelection::Default))
        .unwrap();
    assert_eq!(a.tab_phase(ids[0]), Some(TabPhase::Draft));
    assert_eq!(
        a.session_draft(ids[0]).unwrap().query.tags[0].as_str(),
        "skyline"
    );
    doc["version"] = 99.into();
    std::fs::write(path, doc.to_string()).unwrap();
    assert!(
        state
            .restore(&mut a, RestoreSession, |_| Some(RatingSelection::Default))
            .is_err()
    );
}

#[tokio::test]
async fn closed_stack_has_a_limit_ignores_private_and_honors_invalidation() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let state = SessionState::new(&paths);
    let mut a = app(&paths, &Media::new());
    let (first, _) = loaded(&mut a, false).await;
    let (second, old) = loaded(&mut a, false).await;
    let (private, _) = loaded(&mut a, true).await;
    for id in [first, second, private] {
        state.close(&mut a, id, 1).unwrap();
        assert!(a.session_draft(id).is_none());
    }
    let reopened = a.reopen_closed().unwrap();
    assert!(a.reopen_closed().is_none());
    assert_eq!(a.privacy(reopened), Some(Privacy::Normal));
    let s = activate(&mut a, reopened);
    assert!(s.feed().resolve(&old).is_none());
    assert_eq!(s.selected_post(), Some(&old.post().id));
    state.close(&mut a, reopened, 1).unwrap();
    a.invalidate_account(&old.post().id.site, AccountScope::Anonymous);
    let id = a.reopen_closed().unwrap();
    assert_eq!(a.tab_phase(id), Some(TabPhase::Draft));
}

#[tokio::test]
async fn failed_save_preserves_live_feed_and_private_unload_needs_no_files() {
    let root = tempfile::tempdir().unwrap();
    let p = paths(root.path());
    let bad = root.path().join("file");
    std::fs::write(&bad, b"x").unwrap();
    let state = SessionState::new(&booru_storage::AppPaths::new(&bad, &bad, &bad));
    let mut a = app(&p, &Media::new());
    let (id, old) = loaded(&mut a, false).await;
    assert!(state.unload(&mut a, id).is_err());
    assert!(a.session(id).unwrap().feed().resolve(&old).is_some());
    let (private, post) = loaded(&mut a, true).await;
    assert!(state.unload(&mut a, private).unwrap());
    assert!(a.session_download(private, &post).is_err());
    let s = activate(&mut a, private);
    assert!(s.feed().resolve(&post).is_none());
    assert_eq!(s.selected_post(), Some(&post.post().id));
}
