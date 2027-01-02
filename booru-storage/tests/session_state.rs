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
    s.view.layout = 2;
    s.view.card_size = Some(210);
    s.view.wrap_tags = true;
    s.view.image_collapsed = true;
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
    assert_eq!(s.view.layout, 2);
    assert_eq!(s.view.card_size, Some(210));
    assert!(s.view.wrap_tags && s.view.image_collapsed);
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

#[tokio::test]
async fn explicit_job_survives_private_unload_and_last_close() {
    let root = tempfile::tempdir().unwrap();
    let p = paths(root.path());
    let state = SessionState::new(&p);
    let media = Media::new();
    let mut a = app(&p, &media);
    let (id, post) = loaded(&mut a, true).await;
    assert!(a.download_query(id).is_none());
    let (normal, other) = loaded(&mut a, false).await;
    assert_eq!(a.download_query(normal).unwrap()[0].as_str(), "skyline");
    let mut rx = a.downloads();
    let job = a.session_enqueue(id, &post).unwrap();
    assert_eq!(a.session_enqueue(normal, &other).unwrap(), job);
    assert_eq!(state.unload_others(&mut a, normal).unwrap(), 1);
    assert!(a.session_enqueue(id, &post).is_err());
    state.close(&mut a, id, 2).unwrap();
    state.close(&mut a, normal, 2).unwrap();
    media.finish.add_permits(1);
    let jobs = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        rx.wait_for(|v| {
            v.iter()
                .any(|j| j.id == job && matches!(j.state, DownloadState::Succeeded))
        }),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(jobs.len(), 1);
    assert!(jobs[0].can_add_to_library);
    assert!(
        booru_storage::MetadataStore::open(&p)
            .unwrap()
            .get_post(&jobs[0].post)
            .unwrap()
            .is_none()
    );
    let path = &jobs[0].saved_file.as_ref().unwrap().path;
    assert!(path.starts_with(p.downloads_dir()));
    assert_eq!(std::fs::read(path).unwrap(), b"original");
}

fn contains_marker(path: &std::path::Path) -> bool {
    if path.is_dir() {
        return std::fs::read_dir(path)
            .unwrap()
            .any(|e| contains_marker(&e.unwrap().path()));
    }
    let marker = b"skyline";
    std::fs::read(path)
        .unwrap()
        .windows(marker.len())
        .any(|s| s == marker)
}

#[tokio::test]
async fn profile_after_exit() {
    use booru_storage::{History, HistoryPolicy};
    use std::process::Command;
    if let Some(dir) = std::env::var_os("BOORUR_TEST_TAB_CHILD") {
        let p = paths(std::path::Path::new(&dir));
        let state = SessionState::new(&p);
        let mut a = app(&p, &Media::new());
        let private = std::env::var_os("PRIVATE_TAB").is_some();
        let (id, post) = loaded(&mut a, private).await;
        let mut h = History::open(&p, HistoryPolicy::Forever, 1).unwrap();
        h.record_search(&a, id, 1).unwrap();
        let s = a.session(id).unwrap();
        let mut rx = s.thumbnails();
        s.set_filtered_visible(&[post]).unwrap();
        drop(
            tokio::time::timeout(
                std::time::Duration::from_secs(5),
                rx.wait_for(|v| {
                    matches!(v.first().map(|c| &c.state), Some(ThumbnailState::Ready(_)))
                }),
            )
            .await
            .unwrap()
            .unwrap(),
        );
        state.unload(&mut a, id).unwrap();
        state.save(&a, &[id], RestoreSession).unwrap();
        // On Windows an ordinary unloaded feed can still hold an exclusive
        // temporary file. The parent checks the ordinary profile after exit.
        if private || !cfg!(windows) {
            assert_ne!(contains_marker(dir.as_ref()), private);
        }
        if std::env::var_os("ABRUPT_EXIT").is_some() {
            std::process::exit(73)
        }
        state.close(&mut a, id, 2).unwrap();
        assert_eq!(a.reopen_closed().is_none(), private);
        return;
    }
    for private in [false, true] {
        for crash in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let mut child = Command::new(std::env::current_exe().unwrap());
            child
                .args(["--exact", "profile_after_exit"])
                .env("BOORUR_TEST_TAB_CHILD", root.path())
                .env("TMPDIR", root.path())
                .env_remove("PRIVATE_TAB")
                .env_remove("ABRUPT_EXIT");
            if private {
                child.env("PRIVATE_TAB", "1");
            }
            if crash {
                child.env("ABRUPT_EXIT", "1");
            }
            assert_eq!(
                child.status().unwrap().code(),
                Some(if crash { 73 } else { 0 })
            );
            assert_ne!(contains_marker(root.path()), private);
            let p = paths(root.path());
            assert_eq!(p.session_file().exists(), !private);
            let mut h = History::open(&p, HistoryPolicy::Forever, 2).unwrap();
            assert_eq!(h.recent(2).unwrap().len(), usize::from(!private));
        }
    }
}

#[tokio::test]
async fn restored_hidden_panel_retains_only_identity_and_requires_new_permission() {
    use booru_core::blacklist::*;
    let root = tempfile::tempdir().unwrap();
    let p = paths(root.path());
    let state = SessionState::new(&p);
    let mut a = app(&p, &Media::new());
    let (id, old) = loaded(&mut a, false).await;
    a.session(id).unwrap().reveal_filtered(false);
    a.background_session(id);
    let policy = UnloadPolicy {
        memory_bytes: Some(10),
        idle: None,
    };
    assert_eq!(state.tick(&mut a, policy, 11).unwrap(), Some(id));
    assert_eq!(state.tick(&mut a, policy, 11).unwrap(), None);
    let rule = Rule {
        id: RuleId(1),
        scope: Scope::Global,
        enabled: true,
        except: Default::default(),
        expression: Expression::parse("night").unwrap().unwrap(),
    };
    let rules = ActiveRules::new(old.post().id.site.clone(), true, &[rule]);
    let s = a
        .activate_session(id, AccountScope::Anonymous, rules, NonZeroU32::MIN, |_| {
            Ok(Catalog::new())
        })
        .unwrap();
    assert!(s.view.panel_open);
    assert_eq!(s.selected_post(), Some(&old.post().id));
    assert!(s.feed().hidden(&old.post().id));
    assert!(s.feed().visible().next().is_none());
    s.reveal_filtered(true);
    let new = s.feed().visible().next().unwrap();
    assert!(a.session_download(id, &old).is_err());
    assert!(a.session_download(id, &new).is_ok());
}

#[tokio::test]
async fn authenticated_results_do_not_cross_process_or_account_boundaries() {
    let root = tempfile::tempdir().unwrap();
    let p = paths(root.path());
    let state = SessionState::new(&p);
    let mut a = app(&p, &Media::new());
    let site = SiteId::new("one").unwrap();
    let id = a.create_session(
        site.clone(),
        SearchQuery::new(vec![Tag::new("skyline").unwrap()]),
    );
    let s = a
        .activate_session(
            id,
            AccountScope::Authenticated(12),
            ActiveRules::new(site, true, &[]),
            NonZeroU32::MIN,
            |_| Ok(Catalog::new()),
        )
        .unwrap();
    let result = s.request_filtered().unwrap().await;
    s.finish_filtered(result).unwrap();
    state.unload(&mut a, id).unwrap();
    state.save(&a, &[id], RestoreSession).unwrap();
    let ids = state
        .restore(&mut a, RestoreSession, |_| Some(RatingSelection::Default))
        .unwrap();
    assert_eq!(a.tab_phase(ids[0]), Some(TabPhase::Draft));
    assert!(activate(&mut a, id).feed().visible().next().is_none());
}

#[tokio::test]
async fn duplicates_never_inherit_temporary_reveal() {
    use booru_core::blacklist::*;
    let root = tempfile::tempdir().unwrap();
    let p = paths(root.path());
    let state = SessionState::new(&p);
    let mut a = app(&p, &Media::new());
    let (id, old) = loaded(&mut a, false).await;
    let rule = Rule {
        id: RuleId(1),
        scope: Scope::Global,
        enabled: true,
        except: Default::default(),
        expression: Expression::parse("night").unwrap().unwrap(),
    };
    let rules = ActiveRules::new(old.post().id.site.clone(), true, &[rule]);
    a.session(id).unwrap().replace_filtered_rules(rules.clone());
    for suspended in [false, true] {
        if suspended {
            state.unload(&mut a, id).unwrap();
        }
        let copy = a.duplicate_session(id).unwrap();
        let s = a
            .activate_session(
                copy,
                AccountScope::Anonymous,
                rules.clone(),
                NonZeroU32::MIN,
                |_| Ok(Catalog::new()),
            )
            .unwrap();
        assert!(s.feed().hidden(&old.post().id));
        assert_eq!(s.selected_post(), Some(&old.post().id));
    }
    let s = a
        .activate_session(id, AccountScope::Anonymous, rules, NonZeroU32::MIN, |_| {
            Ok(Catalog::new())
        })
        .unwrap();
    assert!(s.feed().temporary());
    assert_eq!(s.feed().visible().count(), 1);
}

#[tokio::test]
async fn dormant_ordinary_results_can_be_evicted_before_first_activation() {
    let root = tempfile::tempdir().unwrap();
    let p = paths(root.path());
    let state = SessionState::new(&p);
    let mut a = app(&p, &Media::new());
    let (id, post) = loaded(&mut a, false).await;
    let copy = a.duplicate_session(id).unwrap();
    assert!(state.unload(&mut a, copy).unwrap());
    state.save(&a, &[id], RestoreSession).unwrap();
    let ids = state
        .restore(&mut a, RestoreSession, |_| Some(RatingSelection::Default))
        .unwrap();
    let policy = UnloadPolicy {
        memory_bytes: Some(10),
        idle: None,
    };
    assert_eq!(state.tick(&mut a, policy, 11).unwrap(), Some(ids[0]));
    assert_eq!(state.tick(&mut a, policy, 11).unwrap(), None);
    for id in [copy, ids[0]] {
        assert_eq!(a.tab_phase(id), Some(TabPhase::Unloaded));
        assert_eq!(activate(&mut a, id).selected_post(), Some(&post.post().id));
    }
}

#[tokio::test]
async fn planned_download_uses_facade_privacy_for_preview_and_saved_path() {
    use std::{fs, sync::Arc, time::Duration};

    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let state = SessionState::new(&paths);
    let media = Media::new();
    let mut facade = app(&paths, &media);
    let (private, private_post) = loaded(&mut facade, true).await;
    let (ordinary, ordinary_post) = loaded(&mut facade, false).await;
    let date = DownloadDate::new(2054, 2, 14).unwrap();
    let options = DownloadOptions {
        root: DownloadRoot::manual(root.path().to_owned()).unwrap(),
        quality: DownloadQuality::Sample,
        template: DownloadTemplate::new(&["{query}", "{site}", "{date}"], "{query}").unwrap(),
    };
    let preview = facade
        .session_download_preview(private, &private_post, &options, Some(date))
        .unwrap();
    assert!(preview.path.ends_with("one/14.02.2054/7.bin"));
    assert_eq!(preview.quality, DownloadQuality::Original);
    let public = facade
        .session_download_preview(ordinary, &ordinary_post, &options, Some(date))
        .unwrap();
    assert!(public.path.ends_with("skyline/one/14.02.2054/skyline.bin"));
    assert!(
        facade
            .session_download_preview(ordinary, &private_post, &options, Some(date))
            .is_err()
    );

    let id = facade
        .session_enqueue_planned(
            private,
            &private_post,
            options.clone(),
            Arc::new(move || Ok(date)),
        )
        .unwrap();
    assert_eq!(
        facade
            .session_enqueue_planned(
                ordinary,
                &ordinary_post,
                options,
                Arc::new(move || Ok(date))
            )
            .unwrap(),
        id
    );
    state.close(&mut facade, private, 2).unwrap();
    state.close(&mut facade, ordinary, 2).unwrap();
    media.finish.add_permits(1);

    let mut view = facade.downloads();
    let jobs = tokio::time::timeout(
        Duration::from_secs(5),
        view.wait_for(|v| {
            v.iter()
                .any(|j| j.id == id && matches!(j.state, DownloadState::Succeeded))
        }),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(jobs.len(), 1);
    let file = jobs[0].saved_file.as_ref().unwrap();
    assert!(file.path.ends_with("one/14.02.2054/7.png"));
    assert_eq!(fs::read(&file.path).unwrap(), b"original");
}

#[tokio::test]
async fn bookmark_confirmation_is_explicit_and_uses_the_private_download_context() {
    use booru_storage::{BookmarkView, MetadataStore};
    use std::{sync::Arc, time::Duration};

    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let media = Media::new();
    let mut facade = app(&paths, &media);
    let mut store = MetadataStore::open(&paths).unwrap();
    let folder = store.create_bookmark_folder(None, "Cities").unwrap();
    let other = store.create_bookmark_folder(None, "Night").unwrap();
    store
        .set_bookmark_rule(
            &BookmarkRule {
                folder,
                site: None,
                tag: Tag::new("skyline").unwrap(),
            },
            true,
        )
        .unwrap();
    let (private, selected) = loaded(&mut facade, true).await;
    assert_eq!(
        facade
            .session_bookmark_suggestions(private, &selected, &store)
            .unwrap(),
        [folder]
    );
    assert!(
        store
            .bookmark_list(BookmarkView::All, |_| RatingSelection::Default)
            .unwrap()
            .is_empty()
    );
    assert!(facade.downloads().borrow().is_empty());

    let destination = root.path().join("exported-originals");
    std::fs::create_dir(&destination).unwrap();
    let options = DownloadOptions {
        root: DownloadRoot::manual(destination).unwrap(),
        quality: DownloadQuality::Sample,
        template: DownloadTemplate::new(&["{query}"], "{id}").unwrap(),
    };
    let original = || BookmarkOriginal {
        options: options.clone(),
        clock: Arc::new(|| DownloadDate::new(2054, 2, 14)),
    };
    let outcome = facade
        .session_save_bookmark(
            private,
            &selected,
            &mut store,
            &[folder, other],
            Some(original()),
        )
        .await
        .unwrap();
    assert!(outcome.added);
    let download = outcome.original.unwrap().unwrap();
    let mut jobs = facade.downloads();
    let repeat = facade
        .session_save_bookmark(private, &selected, &mut store, &[folder], Some(original()))
        .await
        .unwrap();
    assert!(!repeat.added);
    assert!(repeat.original.is_none());
    assert!(
        store
            .bookmark_list(BookmarkView::Folder(other), |_| RatingSelection::Default)
            .unwrap()
            .is_empty()
    );

    facade.close_session(private);
    assert!(
        facade
            .session_save_bookmark(private, &selected, &mut store, &[], None)
            .await
            .is_err()
    );
    media.finish.add_permits(1);
    let jobs = tokio::time::timeout(
        Duration::from_secs(5),
        jobs.wait_for(|jobs| {
            jobs.iter()
                .any(|job| job.id == download && !job.state.active())
        }),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(jobs.len(), 1);
    assert!(
        matches!(jobs[0].state, DownloadState::Succeeded),
        "{:?}",
        jobs[0]
    );
    let saved = jobs[0].saved_file.as_ref().unwrap();
    assert!(saved.path.ends_with("exported-originals/7.png"));
    assert_eq!(std::fs::read(&saved.path).unwrap(), b"original");
    assert_eq!(
        store
            .bookmark_list(BookmarkView::All, |_| RatingSelection::Default)
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn confirmed_private_preview_survives_blacklist_and_cache_clear() {
    use booru_core::blacklist::{Expression, Rule, RuleId, Scope};
    use booru_storage::{BookmarkView, CachePolicy, CacheStore, MetadataStore};
    use std::time::Duration;

    const GIF: &[u8] = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let mut facade = app(&paths, &Media::with_thumbnail(GIF));
    let (tab, selected) = loaded(&mut facade, true).await;
    let session = facade.session(tab).unwrap();
    let mut thumbnails = session.thumbnails();
    session
        .set_filtered_visible(std::slice::from_ref(&selected))
        .unwrap();
    drop(
        tokio::time::timeout(
            Duration::from_secs(5),
            thumbnails.wait_for(|cards| {
                cards
                    .iter()
                    .any(|card| matches!(card.state, ThumbnailState::Ready(_)))
            }),
        )
        .await
        .unwrap()
        .unwrap(),
    );

    session.set_filtered_visible(&[]).unwrap();
    assert!(thumbnails.borrow().is_empty());
    let mut store = MetadataStore::open(&paths).unwrap();
    let before = store
        .bookmark_list(BookmarkView::All, |_| RatingSelection::Default)
        .unwrap();
    assert!(before.is_empty());
    let detached = facade.session_bookmark_preview(tab, &selected).unwrap();
    assert_eq!(detached.await.unwrap().as_deref(), Some(GIF));
    let saved = facade
        .session_save_bookmark(tab, &selected, &mut store, &[], None)
        .await
        .unwrap();
    assert!(saved.added && saved.original.is_none());
    assert!(facade.downloads().borrow().is_empty());
    let site = selected.post().id.site.clone();
    let session = facade.session(tab).unwrap();
    session.reveal_filtered(false);
    session.replace_filtered_rules(ActiveRules::new(
        site,
        true,
        &[Rule {
            id: RuleId(1),
            scope: Scope::Global,
            enabled: true,
            except: Default::default(),
            expression: Expression::parse("skyline").unwrap().unwrap(),
        }],
    ));
    assert_eq!(session.feed().visible().count(), 0);
    assert!(
        facade
            .session_save_bookmark(tab, &selected, &mut store, &[], None)
            .await
            .is_err()
    );
    drop(facade);
    drop(store);
    assert_eq!(
        CacheStore::open(&paths, CachePolicy::default())
            .unwrap()
            .clear()
            .unwrap(),
        0
    );
    let store = MetadataStore::open(&paths).unwrap();
    let posts = store
        .bookmark_list(BookmarkView::All, |_| RatingSelection::Default)
        .unwrap();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].preview_url(), None);
    assert_eq!(
        store
            .bookmark_thumbnail(&posts[0].id, |_| RatingSelection::Default)
            .unwrap()
            .unwrap()
            .bytes,
        GIF
    );
}

#[tokio::test]
async fn active_index_skips_private_and_closed_budget_drops_large_feed() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let state = SessionState::new(&paths);
    let mut a = app(&paths, &Media::new());
    let (one, _) = loaded(&mut a, false).await;
    let (private, _) = loaded(&mut a, true).await;
    let (two, _) = loaded(&mut a, false).await;
    state
        .save_active(&a, &[one, private, two], RestoreSession, Some(two))
        .unwrap();
    let (ids, active) = state
        .restore_active(&mut a, RestoreSession, |_| Some(RatingSelection::Default))
        .unwrap();
    assert_eq!(ids.len(), 2);
    assert_eq!(active, Some(ids[1]));
    assert!(state.close_bounded(&mut a, one, 10, 1).unwrap());
    let back = a.reopen_closed().unwrap();
    assert_eq!(a.tab_phase(back), Some(TabPhase::Draft));
}

#[tokio::test]
async fn restart_reveal_requires_opt_in_at_both_ends() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let mut a = app(&paths, &Media::new());
    let (id, _) = loaded(&mut a, false).await;
    for (save, read) in [(true, true), (false, true), (true, false)] {
        let mut state = SessionState::new(&paths);
        state.keep_reveal(save);
        state.save(&a, &[id], RestoreSession).unwrap();
        state.keep_reveal(read);
        let ids = state
            .restore(&mut a, RestoreSession, |_| Some(RatingSelection::Default))
            .unwrap();
        assert_eq!(activate(&mut a, ids[0]).feed().temporary(), save && read);
    }
    let p: booru_storage::GuiPreferences = serde_json::from_str("{}").unwrap();
    assert!(p.reset_search && p.reset_site && p.reset_restart);
}
