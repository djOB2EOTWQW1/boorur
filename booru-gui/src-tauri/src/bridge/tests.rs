use super::*;
use serde_json::{Value, json};
use std::time::Duration;
use tauri::{http::Request, ipc::InvokeResponseBody};
use tokio::sync::mpsc;

struct Client {
    bridge: Bridge,
    events: mpsc::UnboundedReceiver<Value>,
    id: String,
}

impl Client {
    fn new() -> Self {
        let bridge = Bridge::default();
        let session = offline::start(bridge.previews.clone()).unwrap();
        Self::connect(bridge, session)
    }

    fn connect(bridge: Bridge, mut session: Session) -> Self {
        let (tx, events) = mpsc::unbounded_channel();
        let id = session.connect(Channel::new(move |message| {
            let InvokeResponseBody::Json(body) = message else {
                panic!("binary event")
            };
            let _ = tx.send(serde_json::from_str(&body).unwrap());
            Ok(())
        }));
        assert!(bridge.session.set(Mutex::new(Some(session))).is_ok());
        Self { bridge, events, id }
    }
    fn scope(&self) -> String {
        let guard = self.bridge.session.get().unwrap().lock().unwrap();
        let generation = guard.as_ref().map(Session::generation).unwrap_or_default();
        format!("{}:{generation}", self.id)
    }
    async fn call(&self, cmd: Value) -> Result<Value> {
        let cmd = serde_json::from_value(cmd).map_err(|_| Error::InvalidArguments)?;
        let reply = self.bridge.call(&self.scope(), cmd).await?;
        Ok(serde_json::to_value(reply).unwrap())
    }
    async fn event(&mut self, ready: impl Fn(&Value) -> bool) -> Value {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let event = self.events.recv().await.unwrap();
                assert!(!event.to_string().contains("fixture://"));
                if ready(&event) {
                    return event;
                }
            }
        })
        .await
        .unwrap()
    }
    fn status(&self, url: &str) -> u16 {
        #[cfg(target_os = "windows")]
        let canonical = format!(
            "booru-preview://localhost/{}",
            url.strip_prefix("http://booru-preview.localhost/").unwrap()
        );
        #[cfg(target_os = "windows")]
        let url = canonical.as_str();
        self.bridge
            .previews
            .lock()
            .unwrap()
            .response("main", &Request::get(url).body(vec![]).unwrap())
            .status()
            .as_u16()
    }
    async fn open(&self) -> Value {
        self.call(json!({"op":"open","site":"danbooru"}))
            .await
            .unwrap()["context"]
            .clone()
    }
    async fn page(&self, context: &Value, revision: u32) -> Value {
        self.call(json!({"op":"search","tags":[],"page":1,"size":10,"context":context,"revision":revision})).await.unwrap()
    }
    async fn ready(&mut self, selection: &Value, revision: u32) -> String {
        self.call(json!({"op":"visible","selections":[selection],"revision":revision}))
            .await
            .unwrap();
        let e = self
            .event(|e| {
                e["kind"] == "thumbnails"
                    && e["revision"] == revision
                    && e["cards"][0]["state"]["status"] == "ready"
            })
            .await;
        assert_eq!(&e["cards"][0]["selection"], selection);
        e["cards"][0]["state"]["uri"].as_str().unwrap().into()
    }
}

#[tokio::test]
async fn filtered_selections_revoke_on_exit_replacement_and_policy_change() {
    let mut c = Client::new();
    let context = c.open().await;
    let page = c.page(&context, 1).await;
    assert_eq!(page["posts"].as_array().unwrap().len(), 2);
    assert_eq!(page["posts"][0]["post"]["number"], u64::MAX.to_string());
    assert_eq!(page["posts"][1]["has_preview"], false);
    assert_eq!(page["skipped"][0]["rating_code"], "?");
    assert_eq!(page["has_next"], true);
    assert!(!page.to_string().contains("fixture://"));
    let sel = &page["posts"][0]["selection"];
    let uri = c.ready(sel, 1).await;
    assert_eq!(c.status(&uri), 200);
    assert_eq!(c.ready(sel, 2).await, uri);
    c.call(json!({"op":"visible","selections":[],"revision":3}))
        .await
        .unwrap();
    assert_eq!(c.status(&uri), 404);
    let next = c.ready(sel, 4).await;
    assert_ne!(uri, next);
    let current = c.page(&context, 2).await;
    assert_eq!(c.status(&next), 404);
    assert!(matches!(
        c.call(json!({"op":"visible","selections":[sel],"revision":5}))
            .await,
        Err(Error::UnknownSelection)
    ));
    let last = c.ready(&current["posts"][0]["selection"], 6).await;
    let explicit = c
        .call(json!({"op":"set_ratings","ratings":["explicit"]}))
        .await
        .unwrap();
    assert_eq!(c.status(&last), 404);
    let current = c.page(&explicit["context"], 3).await;
    assert_eq!(current["posts"].as_array().unwrap().len(), 1);
    let sel = &current["posts"][0]["selection"];
    let private = c.ready(sel, 7).await;
    let empty = c
        .call(json!({"op":"set_ratings","ratings":[]}))
        .await
        .unwrap();
    assert_eq!(c.status(&private), 404);
    assert_eq!(c.page(&empty["context"], 4).await["posts"], json!([]));
    for op in ["download_preview", "enqueue"] {
        assert!(matches!(
            c.call(json!({"op":op,"selection":sel})).await,
            Err(Error::UnknownSelection)
        ));
    }
}

#[tokio::test]
async fn stale_search_success_and_failure_cannot_replace_the_latest_page() {
    let mut c = Client::new();
    let context = c.open().await;
    let ctx = context.as_str().unwrap();
    let request = PageRequest {
        number: 1.try_into().unwrap(),
        size: 10.try_into().unwrap(),
    };
    let pending = c
        .bridge
        .with_client(&c.scope(), |s| s.search(ctx, 1, vec![], request))
        .unwrap();
    let latest = c.page(&context, 2).await;
    let result = pending.await;
    assert!(matches!(
        c.bridge
            .with_client(&c.scope(), |s| s.finish(ctx, 1, result)),
        Err(Error::Stale)
    ));
    let uri = c.ready(&latest["posts"][0]["selection"], 1).await;
    let pending = c
        .bridge
        .with_client(&c.scope(), |s| s.search(ctx, 3, vec![], request))
        .unwrap();
    c.open().await;
    drop(pending);
    assert!(matches!(
        c.bridge
            .with_client(&c.scope(), |s| s.finish(ctx, 3, Err(Error::Unavailable))),
        Err(Error::Stale)
    ));
    assert_eq!(c.status(&uri), 404);
    c.call(json!({"op":"disconnect"})).await.unwrap();
    assert!(matches!(
        c.call(json!({"op":"ratings"})).await,
        Err(Error::Stale)
    ));
}

#[tokio::test]
async fn suggestions_retain_counts_and_invalid_payloads_fail_closed() {
    let mut c = Client::new();
    assert!(matches!(
        c.call(json!({"op":"suggest","prefix":"sk","revision":1}))
            .await,
        Err(Error::SiteRequired)
    ));
    c.open().await;
    for command in [
        json!({"op":"set_ratings","ratings":["other"]}),
        json!({"op":"suggest","revision":1,"prefix":"sk","limit":0}),
        json!({"op":"download","selection":"1","url":"file:///x"}),
        json!({"op":"visible","selections":[1],"revision":1}),
    ] {
        assert!(matches!(
            c.call(command).await,
            Err(Error::InvalidArguments)
        ));
    }
    c.call(json!({"op":"suggest","prefix":"sk","revision":2}))
        .await
        .unwrap();
    let ready = c
        .event(|e| e["kind"] == "suggestions" && e["state"]["status"] == "ready")
        .await;
    assert_eq!(ready["revision"], 2);
    assert_eq!(
        ready["state"]["items"][0]["post_count"],
        u64::MAX.to_string()
    );
}

#[tokio::test]
async fn queue_survives_site_switch_and_retry_keeps_the_job_id() {
    let mut c = Client::new();
    let page = c.page(&c.open().await, 1).await;
    let sel = &page["posts"][0]["selection"];
    let add = json!({"op":"enqueue","selection":sel});
    let job = c.call(add.clone()).await.unwrap();
    assert_eq!(job, c.call(add).await.unwrap());
    let id = &job["job_id"];
    c.call(json!({"op":"open","site":"yande.re"}))
        .await
        .unwrap();
    let cancel = c.call(json!({"op":"cancel","job_id":id})).await.unwrap();
    assert_eq!(cancel["status"], "requested");
    c.event(|e| e["jobs"][0]["state"]["status"] == "cancelled")
        .await;
    assert_eq!(
        job,
        c.call(json!({"op":"retry","job_id":id})).await.unwrap()
    );
    c.event(|e| e["jobs"][0]["state"]["status"] == "running")
        .await;
    let done = c
        .event(|e| e["jobs"][0]["state"]["status"] == "succeeded")
        .await;
    assert_eq!(done["jobs"][0]["post"]["site"], "danbooru");
    assert_eq!(done["jobs"][0]["job_id"], *id);
    assert_eq!(
        done["jobs"],
        c.call(json!({"op":"jobs"})).await.unwrap()["jobs"]
    );
    assert!(matches!(
        c.call(json!({"op":"retry","job_id":id})).await,
        Err(Error::InvalidJobState)
    ));
}

#[tokio::test]
async fn preview_and_planned_download_use_current_preferences_only() {
    let mut c = Client::new();
    let page = c.page(&c.open().await, 1).await;
    assert!(matches!(
        c.call(json!({"op":"enqueue","selection":page["posts"][1]["selection"]}))
            .await,
        Err(Error::MissingOriginalUrl)
    ));
    let selection = &page["posts"][0]["selection"];
    for op in ["download", "save_as", "enqueue", "open_saved", "open_post"] {
        assert!(
            c.call(json!({"op":op,"selection":selection,"path":"/tmp/evil"}))
                .await
                .is_err()
        );
    }
    let preview = c
        .call(json!({"op":"download_preview","selection":selection}))
        .await
        .unwrap();
    assert_eq!(preview["quality"], "original");
    c.call(json!({"op":"enqueue","selection":selection}))
        .await
        .unwrap();
    let done = c
        .event(|e| e["jobs"][0]["state"]["status"] == "succeeded")
        .await;
    let job = &done["jobs"][0];
    assert_eq!(job["quality"], "original");
    let file = &job["saved_file"];
    let bytes = std::fs::read(file["path"].as_str().unwrap()).unwrap();
    assert_eq!(bytes, include_bytes!("../../icons/icon.png"));
    assert_eq!(file["bytes_written"], bytes.len().to_string());
}

#[tokio::test]
async fn batch_download_uses_each_adapter_and_applies_one_set_of_preferences() {
    let mut c = Client::new();
    let directory = tempfile::tempdir().unwrap();
    c.call(json!({
        "op":"edit_preferences","revision":"0","edit":{"kind":"welcome","site":"danbooru"}
    }))
    .await
    .unwrap();
    let prefs = c.call(json!({"op":"preferences"})).await.unwrap();
    let settings = c
        .bridge
        .with_client(&c.scope(), |s| {
            s.attach("settings", Channel::new(|_| Ok(())))
        })
        .unwrap();
    c.bridge.aux("settings", &settings, serde_json::from_value(json!({
        "op":"edit_preferences", "revision":prefs["preferences"]["revision"],
        "edit":{"kind":"download_scheme", "quality":"sample", "folders":["{site}"], "filename":"{id}"}
    })).unwrap()).unwrap();
    for (index, site) in ["danbooru", "yande.re", "gelbooru"].into_iter().enumerate() {
        let open = c.call(json!({"op":"open","site":site})).await.unwrap();
        let page = c.call(json!({
            "op":"search","context":open["context"],"revision":1,"tags":["panelquality"],"page":1,"size":50
        })).await.unwrap();
        assert_eq!(
            page["posts"][0]["tags"],
            json!([
            {"name":"panelquality","category":null},{"name":"sky","category":"artist"},
            {"name":"ink","category":"general"},{"name":"sky","category":"artist"}])
        );
        let selection = |number: &str| {
            page["posts"]
                .as_array()
                .unwrap()
                .iter()
                .find(|post| post["post"]["number"] == number)
                .unwrap()["selection"]
                .as_str()
                .unwrap()
        };
        let token = page["token"].as_str().unwrap();
        let keys = || {
            ["1", "2", "6", "1"]
                .map(|number| selection(number).to_owned())
                .to_vec()
        };
        let reply = c
            .bridge
            .with_client(&c.scope(), |s| {
                s.enqueue_batch(token, keys(), Some(directory.path().to_owned()))
            })
            .unwrap();
        assert_eq!(
            serde_json::to_value(reply).unwrap(),
            json!({
                "added":2, "active":0, "unavailable":[selection("6")]
            })
        );
        let repeat = c
            .call(json!({
                "op":"enqueue_batch", "token":token, "selections":keys(), "choose_folder":false
            }))
            .await
            .unwrap();
        assert_eq!(
            repeat,
            json!({"added":0,"active":2,"unavailable":[selection("6")]})
        );
        let saved = c
            .event(|event| {
                event["jobs"].as_array().is_some_and(|jobs| {
                    jobs.len() == (index + 1) * 2
                        && jobs.iter().all(|job| job["state"]["status"] == "succeeded")
                })
            })
            .await;
        let library = c
            .call(json!({"op":"local_media_list","query":"sky"}))
            .await
            .unwrap();
        let local = library["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["post"]["site"] == site)
            .unwrap();
        assert_eq!(local["tags"], page["posts"][0]["tags"]);
        for (job, quality) in saved["jobs"].as_array().unwrap()[index * 2..]
            .iter()
            .zip(["sample", "original"])
        {
            assert_eq!(job["quality"], quality);
            assert_eq!(job["post"]["site"], site);
            let path = std::path::Path::new(job["saved_file"]["path"].as_str().unwrap())
                .canonicalize()
                .unwrap();
            let expected = directory.path().join(site).canonicalize().unwrap();
            assert_eq!(path.parent(), Some(expected.as_path()));
            assert!(path.is_file());
        }
    }
    assert_eq!(
        c.call(json!({"op":"preferences"})).await.unwrap()["preferences"]["download_folder"],
        prefs["preferences"]["download_folder"]
    );
}

#[tokio::test]
async fn batch_permissions_expire_but_selection_scope_survives_tab_switch_and_pagination() {
    let c = Client::new();
    let context = c.open().await;
    let page = c.page(&context, 1).await;
    let resumed = c.call(json!({"op":"resume"})).await.unwrap();
    let more = c
        .call(json!({"op":"load_more","context":context,"after":1,"revision":2}))
        .await
        .unwrap();
    assert_eq!(more["selection_scope"], page["selection_scope"]);
    c.call(json!({"op":"new_tab"})).await.unwrap();
    let restored = c
        .call(json!({"op":"activate","tab":resumed["tab"]}))
        .await
        .unwrap();
    assert_eq!(restored["selection_scope"], page["selection_scope"]);
    assert_ne!(restored["token"], page["token"]);
    let batch = |page: &Value| {
        json!({
            "op":"enqueue_batch","token":page["token"],"selections":[page["posts"][0]["selection"]],"choose_folder":false
        })
    };
    assert!(matches!(c.call(batch(&page)).await, Err(Error::Stale)));
    c.call(json!({"op":"reveal","token":restored["token"],"shown":true}))
        .await
        .unwrap();
    assert!(matches!(c.call(batch(&restored)).await, Err(Error::Stale)));
    let refiltered = c.call(json!({"op":"resume"})).await.unwrap();
    assert_ne!(refiltered["selection_scope"], restored["selection_scope"]);
    c.call(json!({"op":"set_ratings","ratings":[]}))
        .await
        .unwrap();
    assert!(matches!(
        c.call(batch(&refiltered)).await,
        Err(Error::Stale)
    ));
    assert_eq!(
        c.call(json!({"op":"jobs"})).await.unwrap()["jobs"],
        json!([])
    );
}

#[tokio::test]
async fn closing_main_releases_the_offline_store_and_revokes_the_last_uri() {
    let mut c = Client::new();
    let page = c.page(&c.open().await, 1).await;
    let selection = &page["posts"][0]["selection"];
    let uri = c.ready(selection, 1).await;
    c.call(json!({"op":"enqueue","selection":selection}))
        .await
        .unwrap();
    let saved = c
        .event(|e| e["jobs"][0]["state"]["status"] == "succeeded")
        .await;
    let file = std::path::Path::new(saved["jobs"][0]["saved_file"]["path"].as_str().unwrap());
    assert!(file.is_file());
    c.bridge.shutdown();
    tokio::time::timeout(Duration::from_secs(3), async {
        while file.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("offline store cleanup");
    assert_eq!(c.status(&uri), 404);
    assert!(matches!(
        c.call(json!({"op":"jobs"})).await,
        Err(Error::Stale)
    ));
}

#[test]
fn metadata_failure_exposes_the_publication_without_internal_diagnostics() {
    let error = booru_core::DownloadError::Metadata {
        file: booru_core::SavedFile {
            published_identity: None,
            path: "test.png".into(),
            bytes_written: u64::MAX,
        },
        source: "backend detail".into(),
    };
    let mut value = serde_json::to_value(Error::from(&error)).unwrap();
    let details = value.as_object_mut().unwrap().remove("details").unwrap();
    assert_eq!(details["source"], "metadata");
    assert!(!details.to_string().contains("backend detail"));
    assert_eq!(
        value,
        json!({
            "code":"metadata_failed","saved_file":{"path":"test.png","bytes_written":u64::MAX.to_string()}
        })
    );
}

#[cfg(not(feature = "bridge-offline"))]
#[tokio::test]
async fn real_adapters_load_config_and_skip_http_for_an_empty_policy() {
    use booru_storage::{AppConfig, AppPaths};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let paths = AppPaths::new(dir.join("config"), dir.join("data"), dir.join("cache"));
    let config = AppConfig {
        ratings: booru_core::RatingSelection::Explicit(Default::default()),
    };
    config.save(&paths).unwrap();
    let bridge = Bridge::default();
    let session = session::from_paths(bridge.previews.clone(), &paths).unwrap();
    let c = Client::connect(bridge, session);
    assert_eq!(
        c.call(json!({"op":"ratings"})).await.unwrap()["ratings"],
        json!([])
    );
    assert!(matches!(
        c.call(json!({"op":"search","context":"","revision":1,"tags":[],"page":1,"size":1}))
            .await,
        Err(Error::SiteRequired)
    ));
    for site in ["danbooru", "yande.re"] {
        let ctx = c.call(json!({"op":"open","site":site})).await.unwrap();
        assert_eq!(
            c.page(&ctx["context"], 1).await,
            json!({"hidden":0,"shown":false,"token":format!("{}-1-0",ctx["context"].as_str().unwrap()),"selection_scope":"1-0-0","posts":[],"has_next":false,"skipped":[]})
        );
        c.call(json!({"op":"close"})).await.unwrap();
    }
    c.call(json!({"op":"set_ratings","ratings":"default"}))
        .await
        .unwrap();
    assert_eq!(AppConfig::load(&paths).unwrap(), config);
    assert!(!paths.metadata_file().exists());
    assert!(!paths.downloads_dir().exists());
}

#[tokio::test]
async fn continuation_preserves_the_visible_page_and_expires_on_replacement() {
    let mut c = Client::new();
    let context = c.open().await;
    let first = c.page(&context, 1).await;
    let sel = &first["posts"][0]["selection"];
    let uri = c.ready(sel, 1).await;
    let more = |after, revision| json!({"op":"load_more","context":context,"after":after,"revision":revision});
    let last = c.call(more(1, 2)).await.unwrap();
    assert_eq!(
        last,
        json!({"token":first["token"],"selection_scope":first["selection_scope"],"shown":false,"hidden":0,"posts":[],"skipped":[],"has_next":false})
    );
    assert_eq!(c.status(&uri), 200);
    assert_eq!(c.ready(sel, 2).await, uri);
    assert!(matches!(c.call(more(2, 3)).await, Err(Error::Stale)));
    c.page(&context, 4).await;
    assert_eq!(c.status(&uri), 404);
    assert!(matches!(c.call(more(1, 5)).await, Err(Error::Stale)));
    c.call(more(4, 6)).await.unwrap();
}

#[tokio::test]
async fn gallery_pages_skip_boundary_duplicates_and_allow_scrolling_back() {
    let mut c = Client::new();
    let context = c.open().await;
    let search = |tags: Value, revision| json!({"op":"search","context":context,"revision":revision,"tags":tags,"page":1,"size":50});
    let first = c.call(search(json!([]), 1)).await.unwrap();
    assert_eq!(first["posts"].as_array().unwrap().len(), 50);
    let initial = &first["posts"][0]["selection"];
    let old = c.ready(initial, 1).await;
    let next = c
        .call(json!({"op":"load_more","after":1,"revision":2,"context":context}))
        .await
        .unwrap();
    assert_eq!(next["posts"].as_array().unwrap().len(), 49);
    assert_ne!(first["posts"][49]["post"], next["posts"][0]["post"]);
    let new = c.ready(&next["posts"][0]["selection"], 2).await;
    assert_eq!(c.status(&old), 404);
    assert_ne!(c.ready(initial, 3).await, old);
    assert_eq!(c.status(&new), 404);
    c.call(search(json!(["sky"]), 3)).await.unwrap();
    assert!(matches!(
        c.call(json!({"op":"visible","revision":4,"selections":[initial]}))
            .await,
        Err(Error::UnknownSelection)
    ));
}

#[tokio::test]
async fn failed_continuation_can_retry_the_same_page() {
    let c = Client::new();
    let context = c.open().await;
    c.call(
        json!({"op":"search","context":context,"revision":1,"tags":["retry"],"page":1,"size":50}),
    )
    .await
    .unwrap();
    let next = |revision| json!({"op":"load_more","after":1,"revision":revision,"context":context});
    assert!(matches!(
        c.call(next(2)).await,
        Err(Error::Transport { .. })
    ));
    let result = c.call(next(3)).await.unwrap();
    assert_eq!(result["posts"][0]["post"]["number"], "51");
}

#[tokio::test]
async fn sample_is_scoped_to_the_focused_visible_selection() {
    let mut c = Client::new();
    let context = c.open().await;
    let page = c
        .call(json!({"op":"search","context":context,"revision":1,"tags":[],"page":1,"size":50}))
        .await
        .unwrap();
    let sel = &page["posts"][0]["selection"];
    assert!(matches!(
        c.call(json!({"op":"visible","selections":[],"focus":sel,"revision":1}))
            .await,
        Err(Error::UnknownSelection)
    ));
    c.call(json!({"op":"visible","selections":[sel],"focus":sel,"revision":2}))
        .await
        .unwrap();
    let sample = c.event(|e| e["kind"] == "sample").await;
    let uri = sample["uri"].as_str().unwrap();
    assert_eq!(c.status(uri), 200);
    c.call(json!({"op":"visible","selections":[sel],"focus":sel,"revision":3}))
        .await
        .unwrap();
    assert_eq!(c.status(uri), 200);
    let thumb = c.ready(sel, 4).await;
    assert_ne!(thumb, uri);
    assert_eq!(c.status(uri), 404);
    c.call(json!({"op":"visible","selections":[sel],"focus":sel,"revision":5}))
        .await
        .unwrap();
    let replacement = c.event(|e| e["kind"] == "sample").await;
    c.call(json!({"op":"set_ratings","ratings":[]}))
        .await
        .unwrap();
    assert_eq!(c.status(replacement["uri"].as_str().unwrap()), 404);
}

#[tokio::test]
async fn directory_and_quit_are_managed_by_rust() {
    let mut c = Client::new();
    let dir = tempfile::tempdir().unwrap();
    let selection = c.page(&c.open().await, 1).await["posts"][0]["selection"].clone();
    let add = json!({"op":"enqueue","selection":selection});
    let key = selection.as_str().unwrap();
    let prefs = c.call(json!({"op":"preferences"})).await.unwrap();
    c.bridge
        .with_client(&c.scope(), |s| s.enqueue(key, Some(dir.path().into())))
        .unwrap();
    assert_eq!(prefs, c.call(json!({"op":"preferences"})).await.unwrap());
    let done = c
        .event(|e| e["jobs"][0]["state"]["status"] == "succeeded")
        .await;
    assert!(
        std::path::Path::new(done["jobs"][0]["saved_file"]["path"].as_str().unwrap())
            .starts_with(dir.path().canonicalize().unwrap())
    );
    c.call(add.clone()).await.unwrap();
    let mut jobs = c
        .bridge
        .with_client(&c.scope(), |s| Ok(s.cancel_all()))
        .unwrap();
    jobs.wait_for(|jobs| jobs.iter().all(|j| !j.state.active()))
        .await
        .unwrap();
    assert!(matches!(c.call(add).await, Err(Error::Stale)));
    assert_eq!(
        c.call(json!({"op":"jobs"})).await.unwrap()["jobs"][1]["state"]["status"],
        "cancelled"
    );
}

#[tokio::test]
async fn second_page_downloads_keep_files_and_metadata_separate_by_site() {
    use booru_core::{PostId, Rating, SiteId};
    use booru_storage::{AppPaths, MetadataStore};

    let mut c = Client::new();
    let root = c
        .bridge
        .with_client(&c.scope(), |s| {
            Ok(s.offline_root.as_ref().unwrap().path().to_owned())
        })
        .unwrap();
    let paths = AppPaths::new(root.join("config"), root.join("data"), root.join("cache"));
    let sites = [
        ("yande.re", Rating::Safe),
        ("danbooru", Rating::General),
        ("gelbooru", Rating::General),
    ];
    for (site, _) in sites {
        let open = c.call(json!({"op":"open","site":site})).await.unwrap();
        let context = &open["context"];
        c.call(json!({
            "op":"search","context":context,"revision":1,"tags":["sky"],"page":1,"size":50
        }))
        .await
        .unwrap();
        let more = c
            .call(json!({
                "op":"load_more","context":context,"after":1,"revision":2
            }))
            .await
            .unwrap();
        // The second page overlaps at #50. #55 has an original but no sample.
        let post = &more["posts"][4];
        assert_eq!(post["post"], json!({"site":site,"number":"55"}));
        c.call(json!({"op":"enqueue","selection":post["selection"]}))
            .await
            .unwrap();
    }

    let done = c
        .event(|e| {
            e["jobs"].as_array().is_some_and(|jobs| {
                jobs.len() == sites.len()
                    && jobs.iter().all(|j| j["state"]["status"] == "succeeded")
            })
        })
        .await;
    let mut store = MetadataStore::open(&paths).unwrap();
    let expected = include_bytes!("samples/large-landscape.webp");
    for (site, rating) in sites {
        let jobs = done["jobs"].as_array().unwrap();
        let job = jobs.iter().find(|j| j["post"]["site"] == site).unwrap();
        assert_eq!(job["post"]["number"], "55");
        let file = paths.downloads_dir().join(format!("{site}/55.webp"));
        assert_eq!(
            job["saved_file"]["path"],
            json!(file.canonicalize().unwrap())
        );
        assert_eq!(
            job["saved_file"]["bytes_written"],
            expected.len().to_string()
        );
        assert_eq!(std::fs::read(file).unwrap(), expected);
        let id = PostId {
            site: SiteId::new(site).unwrap(),
            number: 55,
        };
        let saved = store.get_post(&id).unwrap().unwrap();
        assert_eq!(saved.rating, rating);
        assert_eq!(
            saved.tags.iter().map(|t| t.as_str()).collect::<Vec<_>>(),
            [
                "sky",
                "clouds",
                "landscape",
                "sunset",
                "mountains",
                "outdoors"
            ]
        );
    }
}

#[tokio::test]
async fn missing_and_failed_samples_finish_with_a_preview_fallback() {
    let mut c = Client::new();
    let context = c.open().await;
    let page = c
        .call(json!({"op":"search","context":context,"revision":1,"tags":[],"page":1,"size":50}))
        .await
        .unwrap();
    // #5 has no sample URL and #7 simulates a failed request.
    for (revision, index) in [(1, 4), (2, 6)] {
        let selection = &page["posts"][index]["selection"];
        c.call(json!({
            "op":"visible", "revision":revision, "selections":[selection], "focus":selection
        }))
        .await
        .unwrap();
        let event = c.event(|e| e["kind"] == "sample").await;
        assert_eq!(
            event,
            json!({"kind":"sample","context":context,"revision":revision,"selection":selection,"uri":null})
        );
    }
}

#[tokio::test]
async fn gelbooru_offline_uses_general_and_rejects_malformed_credentials() {
    let client = Client::new();
    let result = client
        .call(json!({"op":"save_gelbooru","user_id":"bad","api_key":"dummy"}))
        .await;
    assert!(matches!(result, Err(Error::AccessDenied)));
    let opened = client
        .call(json!({"op":"open","site":"gelbooru"}))
        .await
        .unwrap();
    let page=client.call(json!({"op":"search","context":opened["context"],"revision":1,"tags":["sky"],"page":1,"size":50})).await.unwrap();
    let posts = page["posts"].as_array().unwrap();
    assert!(!posts.is_empty());
    assert!(
        posts
            .iter()
            .all(|p| p["post"]["site"] == "gelbooru" && p["rating"] == "general")
    );
}

#[tokio::test]
async fn reconnect_retires_access_but_keeps_loaded_posts() {
    let mut c = Client::new();
    let ctx = c.open().await;
    let page = c.page(&ctx, 1).await;
    let sel = &page["posts"][0]["selection"];
    let uri = c.ready(sel, 1).await;
    let id = c
        .bridge
        .with_client(&c.scope(), |s| Ok(s.connect(Channel::new(|_| Ok(())))))
        .unwrap();
    assert_eq!(c.status(&uri), 404);
    assert!(matches!(
        c.call(json!({"op":"jobs"})).await,
        Err(Error::Stale)
    ));
    c.id = id;
    let resumed = c.call(json!({"op":"resume"})).await.unwrap();
    assert_eq!(resumed["posts"][0]["post"], page["posts"][0]["post"]);
    assert_ne!(&resumed["posts"][0]["selection"], sel);
    assert!(matches!(
        c.call(json!({"op":"enqueue","selection":sel})).await,
        Err(Error::UnknownSelection)
    ));
}

#[tokio::test]
async fn tab_switch_rekeys_the_same_post_and_preserves_continuation() {
    let mut c = Client::new();
    let ctx = c.open().await;
    let a = c.page(&ctx, 1).await;
    let key = &a["posts"][0]["selection"];
    let uri = c.ready(key, 1).await;
    let first = c.call(json!({"op":"resume"})).await.unwrap();
    let second = c.call(json!({"op":"new_tab"})).await.unwrap();
    assert_eq!(c.status(&uri), 404);
    let ctx2 = c.open().await;
    let page = c.page(&ctx2, 1).await;
    assert_ne!(page["posts"][0]["selection"], *key);
    assert!(matches!(
        c.call(json!({"op":"enqueue","selection":key})).await,
        Err(Error::UnknownSelection)
    ));
    assert!(matches!(
        c.call(json!({"op":"activate","tab":"9999"})).await,
        Err(Error::Stale)
    ));
    c.call(json!({"op":"unload","tab":first["tab"]}))
        .await
        .unwrap();
    let back = c
        .call(json!({"op":"activate","tab":first["tab"]}))
        .await
        .unwrap();
    assert_eq!(back["posts"][0]["post"], a["posts"][0]["post"]);
    assert_ne!(back["posts"][0]["selection"], *key);
    c.call(json!({"op":"load_more","after":1,"revision":2,"context":back["context"]}))
        .await
        .unwrap();
    c.call(json!({"op":"drop_tab","tab":second["tab"]}))
        .await
        .unwrap();
    assert!(
        c.call(json!({"op":"activate","tab":second["tab"]}))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn roles_reject_cross_window_calls_and_policy_retires_pending_work() {
    let mut c = Client::new();
    let context = c.open().await;
    let page = c.page(&context, 1).await;
    let selection = &page["posts"][0]["selection"];
    let uri = c.ready(selection, 1).await;
    let channel = || Channel::new(|_| Ok(()));
    let settings = c
        .bridge
        .with_client(&c.scope(), |s| s.attach("settings", channel()))
        .unwrap();
    let viewer = c
        .bridge
        .with_client(&c.scope(), |s| s.attach("viewer", channel()))
        .unwrap();
    assert_eq!(c.status(&uri), 200);
    let aux = |label: &str, id: &str, cmd: Value| {
        c.bridge
            .aux(label, id, serde_json::from_value(cmd).unwrap())
            .map(|r| serde_json::to_value(r).unwrap())
    };
    for (label, id) in [("settings", &settings), ("viewer", &viewer)] {
        assert!(aux(label, id, json!({"op":"jobs"})).is_err());
        assert!(aux(label, &c.id, json!({"op":"disconnect"})).is_err());
        assert!(c.bridge.with_client(id, |_| Ok(())).is_err());
    }
    assert!(
        aux(
            "settings",
            &viewer,
            json!({"op":"policy","site":"danbooru"})
        )
        .is_err()
    );
    let read = json!({"op":"policy","site":"danbooru"});
    let rev = aux("settings", &settings, read.clone()).unwrap()["revision"].clone();
    let cmd = json!({"op":"change_policy","site":"danbooru","revision":rev,"ratings":[]});
    let pending = c
        .bridge
        .with_client(&c.scope(), |s| {
            s.search(
                context.as_str().unwrap(),
                2,
                vec![],
                PageRequest {
                    number: 1.try_into().unwrap(),
                    size: 10.try_into().unwrap(),
                },
            )
        })
        .unwrap();
    aux("settings", &settings, cmd.clone()).unwrap();
    assert!(aux("settings", &settings, cmd).is_err());
    let result = pending.await;
    assert!(matches!(
        c.bridge.with_client(&c.scope(), |s| s.finish(
            context.as_str().unwrap(),
            2,
            result
        )),
        Err(Error::Stale)
    ));
    assert_eq!(c.status(&uri), 404);
    let new = c.open().await;
    assert_eq!(c.page(&new, 1).await["posts"], json!([]));
    c.bridge
        .with_client(&c.scope(), |s| s.attach("settings", channel()))
        .unwrap();
    assert!(aux("settings", &settings, read).is_err());
}

#[tokio::test]
async fn viewer_has_only_the_granted_focus_until_revocation() {
    let c = Client::new();
    let context = c.open().await;
    let page = c.page(&context, 1).await;
    let key = &page["posts"][0]["selection"];
    let viewer = c
        .bridge
        .with_client(&c.scope(), |s| s.attach("viewer", Channel::new(|_| Ok(()))))
        .unwrap();
    let view = || {
        c.bridge.aux(
            "viewer",
            &viewer,
            serde_json::from_value(json!({"op":"view"})).unwrap(),
        )
    };
    let grant = json!({"op":"grant_view","selection":key});
    assert!(c.call(grant.clone()).await.is_err());
    c.call(json!({"op":"visible","selections":[key],"focus":key,"revision":1}))
        .await
        .unwrap();
    assert!(view().is_err());
    c.call(grant).await.unwrap();
    let result = serde_json::to_value(view().unwrap()).unwrap();
    assert_eq!(result["post"], page["posts"][0]["post"]);
    assert!(result.get("selection").is_none());
    c.call(json!({"op":"visible","selections":[],"revision":2}))
        .await
        .unwrap();
    assert!(view().is_err());
}

#[tokio::test]
async fn inherited_defaults_and_single_close_prompt_survive_the_transition() {
    let mut c = Client::new();
    let opened = c
        .call(json!({"op":"open","site":"danbooru"}))
        .await
        .unwrap();
    assert_eq!(opened["ratings"], "default");
    let page = c.page(&opened["context"], 1).await;
    c.call(json!({"op":"enqueue","selection":page["posts"][0]["selection"]}))
        .await
        .unwrap();
    c.bridge
        .with_client(&c.scope(), |s| {
            assert!(s.prevent_close());
            assert!(s.prevent_close());
            Ok(())
        })
        .unwrap();
    c.event(|e| e["kind"] == "confirm_quit").await;
    while let Ok(event) = c.events.try_recv() {
        assert_ne!(event["kind"], "confirm_quit");
    }
}

#[tokio::test]
async fn immediate_continuation_after_switch_does_not_wait_for_retired_request() {
    let c = Client::new();
    let ctx = c.open().await;
    c.page(&ctx, 1).await;
    let pending = c
        .bridge
        .with_client(&c.scope(), |s| s.load_more(ctx.as_str().unwrap(), 2, 1))
        .unwrap();
    c.call(json!({"op":"new_tab"})).await.unwrap();
    let restored = c.call(json!({"op":"activate","tab":"0"})).await.unwrap();
    c.call(json!({"op":"load_more","after":1,"revision":3,"context":restored["context"]}))
        .await
        .unwrap();
    let result = pending.await;
    assert!(matches!(
        c.bridge
            .with_client(&c.scope(), |s| s.finish(ctx.as_str().unwrap(), 2, result)),
        Err(Error::Stale)
    ));
}

#[cfg(not(feature = "bridge-offline"))]
#[tokio::test]
async fn stale_account_provider_cannot_be_installed_after_replacement() {
    let c = Client::new();
    c.open().await;
    c.bridge
        .with_client(&c.scope(), |s| {
            let provider = (s.provider)("gelbooru")?;
            let generation = s.account_generation();
            s.account_changed();
            assert!(matches!(s.open(provider, generation), Err(Error::Stale)));
            Ok(())
        })
        .unwrap();
}

#[tokio::test]
async fn welcome_and_settings_share_a_revision_and_enforce_roles() {
    let mut c = Client::new();
    let (send, mut updates) = mpsc::unbounded_channel::<Value>();
    let events = Channel::new(move |message| {
        let InvokeResponseBody::Json(body) = message else {
            panic!("binary event")
        };
        let _ = send.send(serde_json::from_str(&body).unwrap());
        Ok(())
    });
    let settings = c
        .bridge
        .with_client(&c.scope(), |s| s.attach("settings", events))
        .unwrap();
    let viewer = c
        .bridge
        .with_client(&c.scope(), |s| s.attach("viewer", Channel::new(|_| Ok(()))))
        .unwrap();
    let read = json!({"op":"preferences"});
    let first = c.call(read.clone()).await.unwrap();
    assert_eq!(first["preferences"]["welcome_completed"], false);
    assert_eq!(first["preferences"]["interface_scale"], 100);
    let edit = json!({"op":"edit_preferences","revision":first["preferences"]["revision"],
        "edit":{"kind":"welcome","site":"danbooru","theme":"B1","interface_scale":125,"ratings":[]}});
    assert!(matches!(
        c.bridge.aux(
            "viewer",
            &viewer,
            serde_json::from_value(read.clone()).unwrap()
        ),
        Err(Error::AccessDenied)
    ));
    let saved = c.call(edit.clone()).await.unwrap();
    assert_eq!(saved["preferences"]["default_site"], "danbooru");
    assert_eq!(saved["preferences"]["welcome_completed"], true);
    assert_eq!(
        saved["preferences"]["sites"]["danbooru"]["effective"],
        json!([])
    );
    assert!(matches!(c.call(edit).await, Err(Error::Stale)));
    assert_eq!(
        c.event(|v| v["kind"] == "preferences").await["preferences"],
        saved["preferences"]
    );
    let update = updates.recv().await.unwrap();
    assert_eq!(update["preferences"], saved["preferences"]);
    let settings_copy = c
        .bridge
        .aux("settings", &settings, serde_json::from_value(read).unwrap())
        .unwrap();
    assert_eq!(serde_json::to_value(settings_copy).unwrap(), saved);
    let prefs=c.bridge.aux("settings",&settings,serde_json::from_value(json!({"op":"edit_preferences","revision":saved["preferences"]["revision"],"edit":{"kind":"startup","mode":"bookmarks"}})).unwrap()).unwrap();
    assert_eq!(
        serde_json::to_value(prefs).unwrap()["preferences"]["startup"],
        "bookmarks"
    );
}

#[tokio::test]
async fn preference_folder_is_a_single_use_native_choice_and_survives_cancel() {
    let c = Client::new();
    let dir = tempfile::tempdir().unwrap();
    let choice = c
        .bridge
        .with_client(&c.scope(), |s| {
            s.new_preference_folder(&c.id, Some(dir.path().into()))
        })
        .unwrap();
    let token = serde_json::to_value(choice).unwrap()["choice"]["token"].clone();
    c.bridge
        .with_client(&c.scope(), |s| s.new_preference_folder(&c.id, None))
        .unwrap();
    let fabricated = c
        .call(json!({"op":"edit_preferences","revision":"0","edit":{
            "kind":"welcome", "site":"yande.re", "path":dir.path()
        }}))
        .await;
    assert!(matches!(fabricated, Err(Error::InvalidArguments)));
    let saved = c
        .call(json!({"op":"edit_preferences","revision":"0","edit":{
            "kind":"welcome", "site":"yande.re", "folder_token":token
        }}))
        .await
        .unwrap();
    assert_eq!(saved["preferences"]["download_folder"], json!(dir.path()));
    assert_eq!(saved["preferences"]["system_folder"], false);
    let settings = c
        .bridge
        .with_client(&c.scope(), |s| {
            s.attach("settings", Channel::new(|_| Ok(())))
        })
        .unwrap();
    let reused: Command =
        serde_json::from_value(json!({"op":"edit_preferences","revision":"1","edit":{
            "kind":"download_folder", "folder_token":token
        }}))
        .unwrap();
    assert!(matches!(
        c.bridge.aux("settings", &settings, reused),
        Err(Error::Stale)
    ));
}

#[cfg(feature = "bridge-offline")]
#[tokio::test]
async fn verified_settings_account_revokes_main_context_without_echoing_credentials() {
    let mut c = Client::new();
    let mut account_events = Vec::new();
    c.call(json!({"op":"open","site":"gelbooru"}))
        .await
        .unwrap();
    let settings = c
        .bridge
        .with_client(&c.scope(), |s| {
            s.attach("settings", Channel::new(|_| Ok(())))
        })
        .unwrap();
    let original = c.scope();
    assert!(matches!(
        c.bridge
            .save_gelbooru(&settings, "8".into(), "rejected".into())
            .await,
        Err(Error::InvalidCredentials)
    ));
    assert_eq!(c.scope(), original);
    let response = c
        .bridge
        .save_gelbooru(&settings, "8".into(), "offlinefixture".into())
        .await
        .unwrap();
    assert!(serde_json::to_value(response).unwrap().is_null());
    assert_ne!(c.scope(), original);
    account_events.push(c.event(|e| e["kind"] == "invalidated").await);
    account_events.push(c.event(|e| e["kind"] == "account_saved").await);
    assert!(
        !serde_json::to_string(&account_events)
            .unwrap()
            .contains("offlinefixture")
    );
    c.bridge
        .with_client(&c.scope(), |s| {
            s.detach("settings");
            Ok(())
        })
        .unwrap();
    assert!(matches!(
        c.bridge
            .save_gelbooru(&settings, "8".into(), "offlinefixture".into())
            .await,
        Err(Error::Stale)
    ));
}

#[tokio::test]
async fn records_only_confirmed_normal_searches_and_preserves_favorite_tags_on_clear() {
    let c = Client::new();
    let root = c
        .bridge
        .with_client(&c.scope(), |s| {
            Ok(s.offline_root.as_ref().unwrap().path().to_path_buf())
        })
        .unwrap();
    let paths =
        booru_storage::AppPaths::new(root.join("config"), root.join("data"), root.join("cache"));
    c.call(json!({"op":"edit_preferences","revision":"0","edit":{
        "kind":"welcome", "site":"danbooru", "history":"forever"
    }}))
    .await
    .unwrap();
    let settings = c
        .bridge
        .with_client(&c.scope(), |s| {
            s.attach("settings", Channel::new(|_| Ok(())))
        })
        .unwrap();
    let context = c.open().await;
    for (revision, tag, record) in [(1, "sky", true), (2, "replay", false)] {
        c.call(
            json!({"op":"search","context":context,"revision":revision,"tags":[tag],
            "record_history":record,"page":1,"size":50}),
        )
        .await
        .unwrap();
    }
    let saved = c
        .call(json!({"op":"search_choices","context":context}))
        .await
        .unwrap();
    assert_eq!(saved["recent"], json!([["sky"]]));
    let mut history =
        booru_storage::History::open(&paths, booru_storage::HistoryPolicy::Forever, 0).unwrap();
    let recent = history.recent(0).unwrap();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].tags[0].as_str(), "sky");
    let site = booru_core::SiteId::new("danbooru").unwrap();
    let favorite = booru_core::Tag::new("sky").unwrap();
    history.favorite(&site, &favorite, true).unwrap();
    c.bridge
        .aux("settings", &settings, Command::ClearHistory)
        .unwrap();
    assert!(history.recent(0).unwrap().is_empty());
    assert_eq!(history.favorites(&site).unwrap(), vec![favorite]);
}

#[tokio::test]
async fn choosing_a_site_does_not_open_a_provider_and_can_be_reversed() {
    let c = Client::new();
    let gelbooru = c
        .call(json!({"op":"choose_site", "site":"gelbooru"}))
        .await
        .unwrap();
    let settings = c.call(json!({"op":"preferences"})).await.unwrap();
    assert_eq!(settings["preferences"]["active_site"], "gelbooru");
    assert_eq!(settings["preferences"]["default_site"], "yande.re");
    assert!(matches!(
        c.call(
            json!({"op":"search","context":gelbooru["context"],"revision":1,
        "tags":[],"page":1,"size":50})
        )
        .await,
        Err(Error::SiteRequired)
    ));
    c.call(json!({"op":"choose_site", "site":"yande.re"}))
        .await
        .unwrap();
    let settings = c.call(json!({"op":"preferences"})).await.unwrap();
    assert_eq!(settings["preferences"]["active_site"], "yande.re");
}

#[cfg(not(feature = "bridge-offline"))]
#[tokio::test]
async fn rejects_an_unavailable_default_site_on_initial_profile_load() {
    let root = tempfile::tempdir().unwrap();
    let paths = booru_storage::AppPaths::new(
        root.path().join("config"),
        root.path().join("data"),
        root.path().join("cache"),
    );
    std::fs::create_dir(paths.config_dir()).unwrap();
    std::fs::write(
        paths.gui_file(),
        r#"{"version":1,"preferences":{"default_site":"future"}}"#,
    )
    .unwrap();
    assert!(matches!(
        session::from_paths(Previews::default(), &paths),
        Err(Error::UnknownSite)
    ));
}

#[tokio::test]
async fn closing_settings_during_verification_prevents_account_write() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let c = Client::new();
    let settings = c
        .bridge
        .with_client(&c.scope(), |s| {
            s.attach("settings", Channel::new(|_| Ok(())))
        })
        .unwrap();
    let (release, verified) = tokio::sync::oneshot::channel();
    let (started, verifying) = tokio::sync::oneshot::channel();
    let wrote = Arc::new(AtomicBool::new(false));
    let writer = Arc::clone(&wrote);
    let account = c.bridge.replace_gelbooru(
        &settings,
        async {
            started.send(()).unwrap();
            verified.await.unwrap();
            Ok(())
        },
        move || {
            writer.store(true, Ordering::SeqCst);
            Ok(())
        },
    );
    let teardown = async {
        verifying.await.unwrap();
        c.bridge
            .with_client(&c.scope(), |s| {
                s.detach("settings");
                Ok(())
            })
            .unwrap();
        release.send(()).unwrap();
    };
    let (result, ()) = tokio::join!(account, teardown);
    assert!(matches!(result, Err(Error::Stale)));
    assert!(!wrote.load(Ordering::SeqCst));
}

#[tokio::test]
async fn database_or_keyring_fault_does_not_invalidate_the_working_account() {
    let c = Client::new();
    let active = c
        .call(json!({"op":"open","site":"gelbooru"}))
        .await
        .unwrap();
    let settings = c
        .bridge
        .with_client(&c.scope(), |s| {
            s.attach("settings", Channel::new(|_| Ok(())))
        })
        .unwrap();
    let result = c
        .bridge
        .replace_gelbooru(&settings, std::future::ready(Ok(())), || {
            Err(Error::CredentialStore)
        })
        .await;
    assert!(matches!(result, Err(Error::CredentialStore)));
    assert_eq!(c.scope().split(':').next_back().unwrap(), active["context"]);
}

#[tokio::test]
async fn dormant_child_duplicate_and_reopen_use_new_permissions() {
    let c = Client::new();
    let ctx = c.open().await;
    let a = c.page(&ctx, 1).await;
    let draft = c
        .call(json!({"op":"draft_tab","site":"yande.re","tags":["sky"]}))
        .await
        .unwrap();
    assert_eq!(draft["entries"].as_array().unwrap().len(), 2);
    assert_eq!(draft["entries"][1]["pending"], true);
    let copy = c.call(json!({"op":"duplicate_tab"})).await.unwrap();
    assert_eq!(copy["posts"][0]["post"], a["posts"][0]["post"]);
    assert_ne!(copy["posts"][0]["selection"], a["posts"][0]["selection"]);
    c.call(json!({"op":"drop_tab","tab":draft["entries"][0]["key"]}))
        .await
        .unwrap();
    let back = c.call(json!({"op":"reopen_tab"})).await.unwrap();
    assert_eq!(back["posts"][0]["post"], a["posts"][0]["post"]);
}

#[tokio::test]
async fn pressure_requires_three_complete_samples_and_protects_active() {
    let c = Client::new();
    let ctx = c.open().await;
    c.page(&ctx, 1).await;
    let original = c.call(json!({"op":"resume"})).await.unwrap();
    c.call(json!({"op":"duplicate_tab"})).await.unwrap();
    let second = c.call(json!({"op":"resume"})).await.unwrap();
    c.call(json!({"op":"duplicate_tab"})).await.unwrap();
    c.call(
        json!({"op":"edit_preferences","revision":"0","edit":{"kind":"welcome","site":"danbooru"}}),
    )
    .await
    .unwrap();
    let settings = c
        .bridge
        .with_client(&c.scope(), |s| {
            s.attach("settings", Channel::new(|_| Ok(())))
        })
        .unwrap();
    let set_limit = |revision: &str, mib| {
        let cmd = json!({"op":"edit_preferences","revision":revision,"edit":{"kind":"unload","minutes":null,"mib":mib}});
        c.bridge
            .aux("settings", &settings, serde_json::from_value(cmd).unwrap())
            .unwrap();
    };
    let sweep = async |used| {
        let reply = c
            .bridge
            .sweep(&c.scope(), std::future::ready(used))
            .await
            .unwrap();
        serde_json::to_value(reply).unwrap()["tab"].clone()
    };
    set_limit("1", 1);
    let high = Some(2 * 1024 * 1024);
    let at_limit = Some(1024 * 1024);
    for used in [high, high, None, high, high, at_limit, high, high] {
        assert!(sweep(used).await.is_null());
    }

    // Discard a reading started before the settings were changed, even when
    // both edits leave the limit at its original value.
    let changed = async {
        set_limit("2", 3);
        set_limit("3", 1);
        high
    };
    let reply = c.bridge.sweep(&c.scope(), changed).await.unwrap();
    assert!(matches!(reply, Reply::Swept { tab: None }));
    for _ in 0..2 {
        assert!(sweep(high).await.is_null());
    }
    assert_eq!(sweep(high).await, original["tab"]);
    for _ in 0..2 {
        assert!(sweep(high).await.is_null());
    }
    assert_eq!(sweep(high).await, second["tab"]);
    let now = c.call(json!({"op":"resume"})).await.unwrap();
    assert_eq!(now["entries"][0]["unloaded"], true);
    assert_eq!(now["entries"][1]["unloaded"], true);
    assert_eq!(now["entries"][2]["unloaded"], false);
    assert_eq!(now["hidden"], 0);
}

#[tokio::test(start_paused = true)]
async fn sweep_serializes_samples_and_unloads_idle_tabs_without_a_measurement() {
    let c = Client::new();
    let ctx = c.open().await;
    c.page(&ctx, 1).await;
    let first = c.call(json!({"op":"resume"})).await.unwrap();
    c.call(json!({"op":"duplicate_tab"})).await.unwrap();
    c.call(
        json!({"op":"edit_preferences","revision":"0","edit":{"kind":"welcome","site":"danbooru"}}),
    )
    .await
    .unwrap();
    let settings = c
        .bridge
        .with_client(&c.scope(), |s| {
            s.attach("settings", Channel::new(|_| Ok(())))
        })
        .unwrap();
    let edit = json!({"op":"edit_preferences","revision":"1","edit":{"kind":"unload","minutes":1,"mib":768}});
    c.bridge
        .aux("settings", &settings, serde_json::from_value(edit).unwrap())
        .unwrap();
    tokio::time::advance(Duration::from_secs(60)).await;
    let scope = c.scope();
    let sample = async {
        let duplicate = c
            .bridge
            .sweep(&scope, async { panic!("overlapping sample") })
            .await
            .unwrap();
        assert!(matches!(duplicate, Reply::Swept { tab: None }));
        None
    };
    let reply = c.bridge.sweep(&scope, sample).await.unwrap();
    assert_eq!(serde_json::to_value(reply).unwrap()["tab"], first["tab"]);
}

#[tokio::test]
async fn background_account_change_keeps_query_without_posts() {
    let c = Client::new();
    let opened = c
        .call(json!({"op":"open","site":"gelbooru"}))
        .await
        .unwrap();
    c.call(json!({"op":"search","context":opened["context"],"revision":1,"tags":["sky"],"page":1,"size":50})).await.unwrap();
    let original = c.call(json!({"op":"resume"})).await.unwrap();
    c.call(json!({"op":"new_tab"})).await.unwrap();
    c.bridge
        .with_client(&c.scope(), |s| Ok(s.account_changed()))
        .unwrap();
    let back = c
        .call(json!({"op":"activate","tab":original["tab"]}))
        .await
        .unwrap();
    assert_eq!(back["entries"][0]["tags"], json!(["sky"]));
    assert_eq!(back["posts"], json!([]));
}

#[tokio::test]
async fn duplicating_a_parked_draft_leaves_the_source_dormant() {
    let c = Client::new();
    c.open().await;
    let draft = c
        .call(json!({"op":"draft_tab","site":"gelbooru","tags":["sky"]}))
        .await
        .unwrap();
    let key = &draft["entries"][1]["key"];
    let copy = c
        .call(json!({"op":"duplicate_tab","tab":key}))
        .await
        .unwrap();
    assert!(copy.get("private").is_none());
    assert_eq!(copy["entries"][1]["pending"], true);
    assert_eq!(copy["entries"][2]["pending"], true);
    assert_eq!(copy["entries"][2]["tags"], json!(["sky"]));
    assert_eq!(copy["opened"], false);
}

#[tokio::test]
async fn failed_exit_keeps_downloads_available() {
    let c = Client::new();
    c.call(
        json!({"op":"edit_preferences","revision":"0","edit":{"kind":"welcome","site":"danbooru"}}),
    )
    .await
    .unwrap();
    c.call(json!({"op":"startup_tabs"})).await.unwrap();
    let ctx = c.open().await;
    let a = c.page(&ctx, 1).await;
    c.bridge
        .with_client(&c.scope(), |s| {
            let root = s.offline_root.as_ref().unwrap().path();
            std::fs::create_dir_all(root.join("data/session.json")).unwrap();
            drop(s.cancel_all());
            assert!(s.prevent_close());
            s.validate_download(a["posts"][0]["selection"].as_str().unwrap())
        })
        .unwrap();
}

#[tokio::test]
async fn favorites_require_current_tag_and_search_choices_respect_context() {
    let c = Client::new();
    let context = c.open().await;
    let page = c.page(&context, 1).await;
    let p = &page["posts"][0];
    assert!(p["media"].is_object());
    let tag = &p["tags"][0]["name"];
    assert!(tag.is_string());
    let save = |name: &Value| json!({"op":"favorite_tag","selection":p["selection"],"tag":name});
    assert!(c.call(save(&json!("invented"))).await.is_err());
    c.call(save(tag)).await.unwrap();
    let req = json!({"op":"search_choices","context":context});
    assert_eq!(
        c.call(req.clone()).await.unwrap()["favorites"],
        json!([tag])
    );
    c.call(json!({"op":"new_tab"})).await.unwrap();
    assert!(c.call(req).await.is_err());
    assert!(c.call(save(tag)).await.is_err());
}

#[tokio::test]
async fn rule_edits_revoke_and_explain_only_current_selections() {
    let mut c = Client::new();
    let context = c.open().await;
    let page = c.page(&context, 1).await;
    let uri = c.ready(&page["posts"][0]["selection"], 1).await;
    c.call(json!({"op":"remember","anchor":page["posts"][0]["selection"],"offset":10,"width":400}))
        .await
        .unwrap();
    let owner = c
        .bridge
        .with_client(&c.scope(), |s| {
            s.attach("settings", Channel::new(|_| Ok(())))
        })
        .unwrap();
    let edit = |text: &str| -> Result<Value> {
        let cmd=serde_json::from_value(json!({"op":"edit_rules","revision":"0","edit":{"kind":"text","scope":"","text":text,"apply":true}})).unwrap();
        Ok(serde_json::to_value(c.bridge.aux("settings", &owner, cmd)?).unwrap())
    };
    assert_eq!(edit("sky\n(").unwrap()["line"], 2);
    assert_eq!(c.status(&uri), 200);
    let saved = edit("sky\nsk*").unwrap();
    assert_eq!(saved["rows"][0]["count"], 2);
    assert!(edit("").is_err());
    assert_eq!(c.status(&uri), 404);
    assert!(c.call(json!({"op":"rules"})).await.is_err());
    let hidden = c.call(json!({"op":"resume"})).await.unwrap();
    assert_eq!(hidden["hidden"], 2);
    assert!(hidden["anchor"].is_null());
    c.call(json!({"op":"reveal","token":hidden["token"],"shown":true}))
        .await
        .unwrap();
    let shown = c.call(json!({"op":"resume"})).await.unwrap();
    let key = &shown["posts"][0]["selection"];
    let why = json!({"op":"why","selection":key});
    assert_eq!(
        c.call(why.clone()).await.unwrap()["reasons"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    c.call(json!({"op":"reveal","token":shown["token"],"shown":false}))
        .await
        .unwrap();
    assert!(c.call(why).await.is_err());
    assert!(
        c.call(json!({"op":"reveal","token":hidden["token"],"shown":true}))
            .await
            .is_err()
    );
}

#[test]
fn text_exchange_roundtrips_and_rejects_bad_input() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rules.txt");
    let text = "# пример\nsk*\n";
    write_rules(&path, text).unwrap();
    assert_eq!(read_rules(&path).unwrap(), text);
    std::fs::write(&path, [0xff]).unwrap();
    assert!(read_rules(&path).is_err());
    assert!(write_rules(dir.path(), text).is_err());
}

#[tokio::test]
async fn overlap_fixture_counts_and_two_tabs() {
    let c = Client::new();
    let context = c.open().await;
    let search = |context: Value| json!({"op":"search","tags":["overlap"],"page":1,"size":50,"context":context,"revision":1});
    let first = c.call(search(context)).await.unwrap();
    assert_eq!(first["posts"].as_array().unwrap().len(), 43);
    let owner = c
        .bridge
        .with_client(&c.scope(), |s| {
            s.attach("settings", Channel::new(|_| Ok(())))
        })
        .unwrap();
    let cmd=serde_json::from_value(json!({"op":"edit_rules","revision":"0","edit":{"kind":"text","scope":"","text":"cat\nwhite","apply":true}})).unwrap();
    let doc = serde_json::to_value(c.bridge.aux("settings", &owner, cmd).unwrap()).unwrap();
    assert_eq!(doc["matched"], 3);
    assert_eq!(doc["rows"][0]["count"], 2);
    assert_eq!(doc["rows"][1]["count"], 2);
    let first = c.call(json!({"op":"resume"})).await.unwrap();
    assert_eq!(first["posts"].as_array().unwrap().len(), 40);
    c.call(json!({"op":"reveal","shown":true,"token":first["token"]}))
        .await
        .unwrap();
    c.call(json!({"op":"new_tab"})).await.unwrap();
    let second = c.call(search(c.open().await)).await.unwrap();
    assert_eq!(second["posts"].as_array().unwrap().len(), 40);
    let restored = c
        .call(json!({"op":"activate","tab":first["tab"]}))
        .await
        .unwrap();
    assert_eq!(restored["posts"].as_array().unwrap().len(), 43);
    assert_eq!(restored["shown"], true);
}

#[tokio::test]
async fn search_and_site_resets_are_independent() {
    for (search, site) in [(true, true), (false, true), (true, false), (false, false)] {
        let c = Client::new();
        c.call(json!({"op":"edit_preferences","revision":"0","edit":{"kind":"welcome","site":"danbooru"}})).await.unwrap();
        let owner = c
            .bridge
            .with_client(&c.scope(), |s| {
                s.attach("settings", Channel::new(|_| Ok(())))
            })
            .unwrap();
        let revision =
            c.call(json!({"op":"preferences"})).await.unwrap()["preferences"]["revision"].clone();
        let cmd=serde_json::from_value(json!({"op":"edit_preferences","revision":revision,"edit":{"kind":"resets","search":search,"site":site,"restart":true}})).unwrap();
        c.bridge.aux("settings", &owner, cmd).unwrap();
        let context = c.open().await;
        let first = c.page(&context, 1).await;
        c.call(json!({"op":"reveal","shown":true,"token":first["token"]}))
            .await
            .unwrap();
        let next = c.page(&context, 2).await;
        assert_eq!(next["shown"], !search);
        if search {
            c.call(json!({"op":"reveal","shown":true,"token":next["token"]}))
                .await
                .unwrap();
        }
        c.call(json!({"op":"choose_site","site":"yande.re"}))
            .await
            .unwrap();
        let opened = c
            .call(json!({"op":"open","site":"yande.re"}))
            .await
            .unwrap();
        let other = c.page(&opened["context"], 1).await;
        assert_eq!(other["shown"], !site);
    }
}

#[tokio::test]
async fn native_choice_rechecks_selection_revision_and_uses_the_confirmed_root() {
    let c = Client::new();
    c.call(
        json!({"op":"edit_preferences","revision":"0","edit":{"kind":"welcome","site":"danbooru"}}),
    )
    .await
    .unwrap();
    let settings = c
        .bridge
        .with_client(&c.scope(), |s| {
            s.attach("settings", Channel::new(|_| Ok(())))
        })
        .unwrap();
    let aux = |v| {
        c.bridge
            .aux("settings", &settings, serde_json::from_value(v).unwrap())
            .map(|r| serde_json::to_value(r).unwrap())
    };
    let page = c.page(&c.open().await, 1).await;
    let key = page["posts"][0]["selection"].as_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    c.bridge
        .finish_choice(&c.scope(), key, "1", None, true)
        .unwrap();
    c.bridge
        .with_client(&c.scope(), |s| {
            assert_eq!(s.begin_choice(key)?, "1");

            Ok(())
        })
        .unwrap();
    assert_eq!(
        c.call(json!({"op":"jobs"})).await.unwrap()["jobs"],
        json!([])
    );
    assert!(matches!(
        aux(json!({"op":"template_preview","folders":[".."],"filename":"{id}"})),
        Err(Error::InvalidTemplate)
    ));
    let example =
        aux(json!({"op":"template_preview","folders":["{query}","{site}"],"filename":"{id}"}))
            .unwrap();
    assert!(
        std::path::Path::new(example["path"].as_str().unwrap())
            .ends_with("sky/gelbooru/5510179.png")
    );
    aux(json!({"op":"edit_preferences","revision":"1","edit":{"kind":"download_scheme","quality":"sample","folders":[],"filename":"{site}-{id}"}})).unwrap();
    assert!(matches!(
        c.bridge
            .finish_choice(&c.scope(), key, "1", Some(dir.path().into()), true),
        Err(Error::Stale)
    ));
    c.bridge
        .finish_choice(&c.scope(), key, "2", Some(dir.path().into()), true)
        .unwrap();
    let prefs = c.call(json!({"op":"preferences"})).await.unwrap();
    assert_eq!(prefs["preferences"]["download_folder"], json!(dir.path()));
    assert_eq!(prefs["preferences"]["download_quality"], "sample");
    assert_eq!(
        c.call(json!({"op":"jobs"})).await.unwrap()["jobs"][0]["quality"],
        "original"
    );
    c.call(json!({"op":"set_ratings","ratings":[]}))
        .await
        .unwrap();
    assert!(
        c.bridge
            .finish_choice(&c.scope(), key, "3", Some(dir.path().into()), true)
            .is_err()
    );
}

#[tokio::test]
#[cfg(target_os = "linux")]
async fn saved_file_targets_are_resolved_by_rust_and_reject_replacement() {
    let mut c = Client::new();
    let page = c.page(&c.open().await, 1).await;
    let key = page["posts"][0]["selection"].as_str().unwrap();
    let file = || c.bridge.with_client(&c.scope(), |s| s.saved("1"));
    assert!(file().is_err());
    c.call(json!({"op":"enqueue","selection":key}))
        .await
        .unwrap();
    c.event(|e| e["jobs"][0]["state"]["status"] == "succeeded")
        .await;
    let saved = c.bridge.with_client(&c.scope(), |s| s.saved("1")).unwrap();
    assert!(open::verified(&saved).is_ok());
    let old = saved.path.with_extension("old");
    std::fs::rename(&saved.path, &old).unwrap();
    assert!(open::verified(&saved).is_err());
    std::os::unix::fs::symlink(&old, &saved.path).unwrap();
    assert!(open::verified(&saved).is_err());
    std::fs::remove_file(&saved.path).unwrap();
    std::fs::copy(&old, &saved.path).unwrap();
    assert!(open::verified(&saved).is_err());
}

#[tokio::test]
async fn opening_post_pages_resolves_only_current_selections() {
    let c = Client::new();
    let mut previous: Option<String> = None;
    for (site, prefix) in [
        ("danbooru", "https://danbooru.donmai.us/posts/"),
        ("yande.re", "https://yande.re/post/show/"),
        (
            "gelbooru",
            "https://gelbooru.com/index.php?page=post&s=view&id=",
        ),
    ] {
        let opened = c.call(json!({"op":"open","site":site})).await.unwrap();
        let page = c.page(&opened["context"], 1).await;
        let key = page["posts"][0]["selection"].as_str().unwrap();
        assert!(matches!(
            c.bridge.open_post_page(&c.scope(), key, |page| {
                assert_eq!(page.url(), format!("{prefix}{}", u64::MAX));
                Ok(Reply::Done)
            }),
            Ok(Reply::Done)
        ));
        if let Some(old) = previous.replace(key.to_owned()) {
            assert!(matches!(
                c.bridge.open_post_page(&c.scope(), &old, |_| {
                    panic!("a selection from the previous site reached the launcher")
                }),
                Err(Error::UnknownSelection)
            ));
        }
    }
    let key = previous.unwrap();
    let settings = c
        .bridge
        .with_client(&c.scope(), |s| {
            s.attach("settings", Channel::new(|_| Ok(())))
        })
        .unwrap();
    assert!(
        c.bridge
            .open_post_page(&settings, &key, |_| {
                panic!("a command from another window reached the launcher")
            })
            .is_err()
    );
    c.call(json!({"op":"set_ratings","ratings":[]}))
        .await
        .unwrap();
    assert!(matches!(
        c.bridge.open_post_page(&c.scope(), &key, |_| {
            panic!("a post excluded by the current ratings reached the launcher")
        }),
        Err(Error::UnknownSelection)
    ));
}

#[test]
fn offline_page_handler_never_launches_an_external_browser() {
    assert!(matches!(
        open::page(open::Page::Github),
        Err(Error::Unavailable)
    ));
}

#[tokio::test]
async fn directory_writer_does_not_lock_queue_or_preference_reads() {
    let c = Client::new();
    let writer = c
        .bridge
        .with_client(&c.scope(), |s| Ok(s.directory_writer()))
        .unwrap();
    let _busy = writer.lock().unwrap();
    assert!(
        c.bridge
            .with_client(&c.scope(), |s| s.execute(Command::Preferences))
            .is_ok()
    );
    assert!(
        c.bridge
            .with_client(&c.scope(), |s| s.execute(Command::Jobs))
            .is_ok()
    );
}

#[tokio::test]
async fn failed_transfer_has_safe_diagnostic_and_explicit_retry() {
    let mut c = Client::new();
    let context = c.open().await;
    let result = c
        .call(
            json!({"op":"search","context":context,"revision":1,"tags":["sky"],"page":1,"size":50}),
        )
        .await
        .unwrap();
    let key = &result["posts"][3]["selection"];
    c.call(json!({"op":"enqueue","selection":key}))
        .await
        .unwrap();
    let event = c
        .event(|e| e["jobs"][0]["state"]["status"] == "failed")
        .await;
    let state = &event["jobs"][0]["state"];
    assert_eq!(state["diagnostic"]["source"], "media");
    assert_eq!(state["diagnostic"]["code"], "http");
    assert_eq!(state["diagnostic"]["http"], 404);
    assert!(state["diagnostic"]["time"].is_number());
    assert!(!state.to_string().contains("sky"));
    assert_eq!(event["jobs"][0]["attempt"], 1);
    tokio::time::sleep(Duration::from_millis(5)).await;
    assert_eq!(
        c.call(json!({"op":"jobs"})).await.unwrap()["jobs"][0]["state"],
        *state
    );
    c.call(json!({"op":"retry","job_id":"1"})).await.unwrap();
    c.event(|e| e["jobs"][0]["state"]["status"] == "failed")
        .await;
}

#[tokio::test]
async fn bookmarks_require_confirmation_and_revoke_local_media() {
    let channel = || Channel::new(|_| Ok(()));
    let mut c = Client::new();
    let ctx = c.open().await;
    let page = c.page(&ctx, 1).await;
    let sel = &page["posts"][0]["selection"];
    c.ready(sel, 1).await;
    let prepare = json!({"op":"bookmark_prepare","selection":sel});
    let draft = c.call(prepare.clone()).await.unwrap();
    let list = json!({"op":"bookmark_list","view":"all","query":"","recent":true,"offset":0});
    assert_eq!(c.call(list.clone()).await.unwrap()["total"], 0);
    let save = json!({"op":"bookmark_save","selection":sel,"revision":draft["revision"],"folders":[],"drafts":["A","B"]});
    assert_eq!(c.call(save.clone()).await.unwrap()["added"], true);
    assert!(matches!(c.call(save).await, Err(Error::Stale)));
    assert_eq!(
        c.call(prepare).await.unwrap()["members"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let library = c.call(list.clone()).await.unwrap();
    assert_eq!(library["total"], 1);
    assert!(!library.to_string().contains("fixture://"));
    let post = &library["posts"][0]["key"];
    let visible = json!({"op":"bookmark_visible","revision":library["revision"],"keys":[post]});
    let images = c.call(visible.clone()).await.unwrap();
    let uri = images["images"][0].as_str().unwrap();
    assert_eq!(c.status(uri), 200);
    let settings = c
        .bridge
        .with_client(&c.scope(), |s| s.attach("settings", channel()))
        .unwrap();
    let policy = |v| {
        c.bridge
            .aux("settings", &settings, serde_json::from_value(v).unwrap())
            .map(|r| serde_json::to_value(r).unwrap())
    };
    assert!(policy(list.clone()).is_err());
    let rev = policy(json!({"op":"policy","site":"danbooru"})).unwrap()["revision"].clone();
    policy(json!({"op":"change_policy","site":"danbooru","revision":rev,"ratings":[]})).unwrap();
    assert_eq!(c.status(uri), 404);
    assert!(c.call(visible).await.is_err());
    assert_eq!(c.call(list).await.unwrap()["total"], 0);
}

#[tokio::test]
async fn bookmark_inspection_revokes_the_previous_focus_and_checks_the_active_list() {
    let mut c = Client::new();
    let ctx = c.open().await;
    let page = c.page(&ctx, 1).await;
    let sel = &page["posts"][0]["selection"];
    c.ready(sel, 1).await;
    let draft = c
        .call(json!({"op":"bookmark_prepare","selection":sel}))
        .await
        .unwrap();
    c.call(json!({"op":"bookmark_save","selection":sel,"revision":draft["revision"],"folders":[],"drafts":[]})).await.unwrap();
    let list = json!({"op":"bookmark_list","view":"unsorted","query":"","recent":true,"offset":0});
    let library = c.call(list.clone()).await.unwrap();
    let key = &library["posts"][0]["key"];
    let inspect = |key| json!({"op":"bookmark_inspect","revision":library["inspection"],"key":key});
    let first = c.call(inspect(key)).await.unwrap();
    let uri = first["image"].as_str().unwrap();
    let permission = first["selection"].as_str().unwrap();
    assert_eq!(c.status(uri), 200);
    c.bridge
        .copy_post(
            &c.scope(),
            permission,
            super::clipboard::Field::Id,
            |text| {
                assert_eq!(text, key.as_str().unwrap().split_once(':').unwrap().1);
                Ok(())
            },
        )
        .unwrap();
    let mut empty = list;
    empty["query"] = json!("impossible_query");
    let empty = c.call(empty).await.unwrap();
    assert_eq!(empty["total"], 0);
    assert_eq!(c.status(uri), 404);
    assert!(
        c.bridge
            .copy_post(&c.scope(), permission, super::clipboard::Field::Id, |_| {
                panic!("stale bookmark was copied")
            })
            .is_err()
    );
    assert!(c.call(inspect(key)).await.is_err());
    assert!(
        c.call(json!({"op":"bookmark_inspect","revision":empty["inspection"],"key":key}))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn bookmark_art_uses_the_bookmark_site_and_checks_its_live_rating() {
    let c = Client::new();
    let root = c
        .bridge
        .with_client(&c.scope(), |s| {
            Ok(s.offline_root.as_ref().unwrap().path().to_owned())
        })
        .unwrap();
    let paths =
        booru_storage::AppPaths::new(root.join("config"), root.join("data"), root.join("cache"));
    let mut store = booru_storage::MetadataStore::open(&paths).unwrap();
    for (site, rating) in [
        ("danbooru", booru_core::Rating::General),
        ("yande.re", booru_core::Rating::Safe),
        ("gelbooru", booru_core::Rating::General),
    ] {
        let id = booru_core::PostId {
            site: booru_core::SiteId::new(site).unwrap(),
            number: u64::MAX,
        };
        let post = booru_core::Post::new(id, vec![], rating, None, None);
        store.save_bookmark(&post, &[], None).unwrap();
    }
    let post = booru_core::Post::new(
        booru_core::PostId {
            site: booru_core::SiteId::new("danbooru").unwrap(),
            number: 1,
        },
        vec![],
        booru_core::Rating::General,
        None,
        None,
    );
    store.save_bookmark(&post, &[], None).unwrap();
    let sample_only = booru_core::Post::new(
        booru_core::PostId {
            site: booru_core::SiteId::new("gelbooru").unwrap(),
            number: 43,
        },
        vec![],
        booru_core::Rating::General,
        None,
        None,
    );
    store.save_bookmark(&sample_only, &[], None).unwrap();
    let page = c
        .call(json!({"op":"bookmark_list","view":"unsorted","query":"","recent":true,"offset":0}))
        .await
        .unwrap();
    let mut previous: Option<String> = None;
    for site in ["danbooru", "yande.re", "gelbooru"] {
        let key = format!("{site}:{}", u64::MAX);
        let focus = c
            .call(json!({"op":"bookmark_inspect","revision":page["inspection"],"key":key}))
            .await
            .unwrap();
        if let Some(uri) = previous.take() {
            assert_eq!(c.status(&uri), 404);
        }
        let art = c
            .call(json!({"op":"bookmark_art","selection":focus["selection"]}))
            .await
            .unwrap();
        let uri = art["image"].as_str().unwrap();
        assert_eq!(c.status(uri), 200);
        assert_eq!(art["download"], true);
        if site == "danbooru" {
            let job = c
                .call(json!({"op":"enqueue","selection":focus["selection"]}))
                .await
                .unwrap();
            assert!(job["job_id"].is_string());
        }
        assert_eq!(art["viewer"], true);
        #[cfg(target_os = "linux")]
        {
            let token = focus["selection"].as_str().unwrap();
            let lease = c
                .bridge
                .with_client(&c.scope(), |s| s.start_view(token))
                .unwrap();
            assert!(lease.valid());
            c.call(json!({"op":"bookmark_inspect","revision":page["inspection"],"key":null}))
                .await
                .unwrap();
            assert!(!lease.valid());
            assert!(
                c.bridge
                    .with_client(&c.scope(), |s| s.start_view(token))
                    .is_err()
            );
        }
        previous = Some(uri.to_owned());
    }
    let sample = c
        .call(json!({"op":"bookmark_inspect","revision":page["inspection"],"key":"gelbooru:43"}))
        .await
        .unwrap();
    let art = c
        .call(json!({"op":"bookmark_art","selection":sample["selection"]}))
        .await
        .unwrap();
    assert_eq!(art["download"], false);
    assert_eq!(art["viewer"], true);
    let focus = c
        .call(json!({"op":"bookmark_inspect","revision":page["inspection"],"key":"danbooru:1"}))
        .await
        .unwrap();
    assert!(matches!(
        c.call(json!({"op":"bookmark_art","selection":focus["selection"]}))
            .await,
        Err(Error::UnknownSelection)
    ));
}

#[tokio::test]
async fn bookmark_exchange_does_not_repeat_automatic_original() {
    let c = Client::new();
    let first = c.call(json!({"op":"preferences"})).await.unwrap();
    assert_eq!(first["preferences"]["bookmark_original"], false);
    let saved=c.call(json!({"op":"edit_preferences","revision":first["preferences"]["revision"],"edit":{"kind":"welcome","site":"danbooru","theme":"A1","interface_scale":100,"ratings":["general"]}})).await.unwrap();
    let settings = c
        .bridge
        .with_client(&c.scope(), |s| {
            s.attach("settings", Channel::new(|_| Ok(())))
        })
        .unwrap();
    c.bridge.aux("settings",&settings,serde_json::from_value(json!({"op":"edit_preferences","revision":saved["preferences"]["revision"],"edit":{"kind":"bookmark_original","enabled":true}})).unwrap()).unwrap();
    let ctx = c.open().await;
    let page = c.page(&ctx, 1).await;
    let sel = &page["posts"][0]["selection"];
    for added in [true, false] {
        let draft = c
            .call(json!({"op":"bookmark_prepare","selection":sel}))
            .await
            .unwrap();
        let result=c.call(json!({"op":"bookmark_save","selection":sel,"revision":draft["revision"],"folders":[],"drafts":[]})).await.unwrap();
        assert_eq!(result, json!({"added":added,"download_failed":false}));
    }
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("exchange.json");
    let list = json!({"op":"bookmark_list","view":"unsorted","query":"","recent":false,"offset":0});
    for op in ["bookmark_export", "bookmark_import", "bookmark_import"] {
        let page = c.call(list.clone()).await.unwrap();
        assert_eq!(page["total"], 1);
        let cmd = serde_json::from_value(json!({"op":op,"revision":page["revision"]})).unwrap();
        c.bridge
            .bookmarks(&c.scope(), cmd, Some(path.clone()))
            .await
            .unwrap();
    }
    assert_eq!(
        c.call(json!({"op":"jobs"})).await.unwrap()["jobs"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn paused_feed_keeps_the_panel_and_rules_do_not_hide_bookmark_covers() {
    let mut c = Client::new();
    let ctx = c.open().await;
    let page = c.page(&ctx, 1).await;
    let sel = &page["posts"][0]["selection"];
    c.ready(sel, 1).await;
    let draft = c
        .call(json!({"op":"bookmark_prepare","selection":sel}))
        .await
        .unwrap();
    c.call(json!({"op":"bookmark_save","selection":sel,"revision":draft["revision"],"folders":[],"drafts":["A"]})).await.unwrap();
    let list = json!({"op":"bookmark_list","view":"all","query":"","recent":true,"offset":0});
    let library = c.call(list.clone()).await.unwrap();
    let folder = &library["folders"][0]["id"];
    let post = &library["posts"][0]["key"];
    c.call(json!({"op":"bookmark_edit","revision":library["revision"],"edit":{"kind":"cover","id":folder,"key":post}})).await.unwrap();
    c.call(json!({"op":"visible","selections":[sel],"focus":sel,"revision":2}))
        .await
        .unwrap();
    c.call(json!({"op":"visible","selections":[],"retain_hidden":true,"revision":3}))
        .await
        .unwrap();
    let before = c.call(list.clone()).await.unwrap();
    let prev = c
        .call(json!({"op":"bookmark_visible","revision":before["revision"],"keys":[post]}))
        .await
        .unwrap();
    let local = prev["images"][0].as_str().unwrap();
    let owner = c
        .bridge
        .with_client(&c.scope(), |s| {
            s.attach("settings", Channel::new(|_| Ok(())))
        })
        .unwrap();
    let edit=serde_json::from_value(json!({"op":"edit_rules","revision":"0","edit":{"kind":"text","scope":"","text":"sky","apply":true}})).unwrap();
    c.bridge.aux("settings", &owner, edit).unwrap();
    let resume = c.call(json!({"op":"resume"})).await.unwrap();
    assert_eq!(c.status(local), 200);
    assert_eq!(resume["hidden_selection"], true);
    let library = c.call(list.clone()).await.unwrap();
    assert_eq!(library["total"], 1);
    let images=c.call(json!({"op":"bookmark_visible","revision":library["revision"],"keys":[post,format!("cover:{}",folder.as_str().unwrap())]})).await.unwrap();
    let uri = images["images"][1].as_str().unwrap();
    assert_eq!(c.status(uri), 200);
    let policy = |v| {
        c.bridge
            .aux("settings", &owner, serde_json::from_value(v).unwrap())
            .map(|r| serde_json::to_value(r).unwrap())
    };
    let rev = policy(json!({"op":"policy","site":"danbooru"})).unwrap()["revision"].clone();
    policy(json!({"op":"change_policy","site":"danbooru","revision":rev,"ratings":[]})).unwrap();
    assert_eq!(c.status(uri), 404);
    assert_eq!(c.call(list).await.unwrap()["folders"][0]["count"], 0);
}
#[tokio::test]
async fn failed_import_keeps_current_library_usable() {
    let c = Client::new();
    let list = json!({"op":"bookmark_list","view":"all","query":"","recent":false,"offset":0});
    let page = c.call(list.clone()).await.unwrap();
    let f = tempfile::NamedTempFile::new().unwrap();
    let cmd = serde_json::from_value(json!({"op":"bookmark_import","revision":page["revision"]}))
        .unwrap();
    assert!(
        c.bridge
            .bookmarks(&c.scope(), cmd, Some(f.path().to_owned()))
            .await
            .is_err()
    );
    assert_eq!(c.call(list).await.unwrap(), page);
}
#[tokio::test]
async fn account_rotation_does_not_invalidate_local_library() {
    let c = Client::new();
    let list = json!({"op":"bookmark_list","view":"all","query":"","recent":false,"offset":0});
    let page = c.call(list.clone()).await.unwrap();
    c.bridge
        .with_client(&c.scope(), |s| Ok(s.account_changed()))
        .unwrap();
    assert_eq!(c.call(list).await.unwrap(), page);
}

#[tokio::test]
async fn bulk_bookmark_selection_spans_pages_and_excludes_late_matches() {
    use booru_core::{PostId, Rating, Tag};
    use booru_storage::{AppPaths, MetadataStore};

    let c = Client::new();
    let root = c
        .bridge
        .with_client(&c.scope(), |s| {
            Ok(s.offline_root.as_ref().unwrap().path().to_owned())
        })
        .unwrap();
    let paths = AppPaths::new(root.join("config"), root.join("data"), root.join("cache"));
    let mut db = MetadataStore::open(&paths).unwrap();
    let sites = ["danbooru", "yande.re", "gelbooru"];
    let make = |number, site: &str, rating| {
        booru_core::Post::new(
            PostId {
                site: booru_core::SiteId::new(site).unwrap(),
                number,
            },
            vec![Tag::new("batch").unwrap()],
            rating,
            None,
            None,
        )
    };
    for n in 0..5_000 {
        let site = sites[n % sites.len()];
        let number = (n / sites.len()) as u64 + 1;
        let rating = if site == "yande.re" {
            Rating::Safe
        } else {
            Rating::General
        };
        db.save_bookmark(&make(number, site, rating), &[], None)
            .unwrap();
    }
    db.save_bookmark(&make(10_000, "danbooru", Rating::Explicit), &[], None)
        .unwrap();

    let list =
        json!({"op":"bookmark_list","view":"unsorted","query":"batch","recent":true,"offset":0});
    let page = c.call(list.clone()).await.unwrap();
    assert_eq!(page["posts"].as_array().unwrap().len(), 200);
    assert_eq!(page["total"], 5000);
    let keys = c
        .call(json!({
            "op":"bookmark_keys","revision":page["revision"],"view":"unsorted","query":"batch"
        }))
        .await
        .unwrap();
    let mut selected = keys["keys"].as_array().unwrap().clone();
    assert_eq!(selected.len(), 5000);
    for site in sites {
        assert!(selected.contains(&json!(format!("{site}:1"))));
    }
    selected.retain(|key| key != "yande.re:1");

    // A late match never becomes part of the confirmed selection.
    db.save_bookmark(&make(10_001, "danbooru", Rating::General), &[], None)
        .unwrap();
    let action = json!({
        "op":"bookmark_remove","revision":page["revision"],"view":"unsorted","query":"batch",
        "keys":selected,"from_folder":false
    });
    let mut stale_selection = action.clone();
    stale_selection["keys"]
        .as_array_mut()
        .unwrap()
        .push(json!("gelbooru:99999"));
    assert!(matches!(c.call(stale_selection).await, Err(Error::Stale)));
    let unchanged = c.call(list.clone()).await.unwrap();
    assert_eq!(unchanged["total"], 5001);
    assert!(matches!(c.call(action.clone()).await, Err(Error::Stale)));
    let mut action = action;
    action["revision"] = unchanged["revision"].clone();
    c.call(action.clone()).await.unwrap();
    assert!(matches!(c.call(action).await, Err(Error::Stale)));
    let remaining = c.call(list).await.unwrap();
    assert_eq!(remaining["total"], 2);
    assert_eq!(remaining["posts"][0]["key"], "danbooru:10001");
    assert_eq!(remaining["posts"][1]["key"], "yande.re:1");
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn native_view_is_independent_of_focus_and_expires_on_reset() {
    let c = Client::new();
    let context = c.open().await;
    let page = c.page(&context, 1).await;
    let first = &page["posts"][0]["selection"];
    let other = page["posts"][1]["selection"].as_str().unwrap();
    c.call(json!({"op":"visible","selections":[first],"focus":first,"revision":1}))
        .await
        .unwrap();
    let request = json!({"op":"viewer","selection":other,"detached":true,"menu":{"items":[],"text":{"loading":"","retry":"","original":"","details":"","failed":"","decode":"","limit":"","missing":""}}});
    let cmd = || serde_json::from_value(request.clone()).unwrap();
    assert!(c.bridge.aux("viewer", "fake", cmd()).is_err());
    c.bridge
        .with_client(&c.scope(), |s| {
            assert!(s.start_view("missing").is_err());
            let old = s.start_view(other)?;
            let current = s.start_view(other)?;
            assert!(!old.valid());
            assert!(current.valid());
            s.end_view();
            assert!(!current.valid());
            Ok(())
        })
        .unwrap();
}

#[test]
fn copy_only_canonical_public_image_hosts() {
    let ok = "https://cdn.donmai.us/original/a.png";
    assert_eq!(clipboard::image("danbooru", ok).unwrap(), ok);
    for url in [
        "https://cdn.donmai.us.evil.invalid/a.png",
        "https://user@cdn.donmai.us/a",
        "http://cdn.donmai.us/a",
        "https://cdn.donmai.us/a?token=x",
        "https://cdn.donmai.us/a#id",
        "https://cdn.donmai.us:123/a",
    ] {
        assert!(clipboard::image("danbooru", url).is_err());
    }
    assert!(clipboard::image("gelbooru", ok).is_err());
}

#[tokio::test]
async fn copy_post_writes_only_current_nonempty_public_fields() {
    use clipboard::Field;
    let c = Client::new();
    let context = c.open().await;
    let page = c
        .call(json!({"op":"search","tags":["clipboard"],"page":1,"size":50,"context":context,"revision":1}))
        .await
        .unwrap();
    let key = page["posts"][0]["selection"].as_str().unwrap();
    let no_original = page["posts"][1]["selection"].as_str().unwrap();
    let scope = c.scope();
    for (field, expected) in [
        (Field::Id, "18446744073709551615"),
        (Field::Tags, "небо 星𠮷"),
        (
            Field::Page,
            "https://danbooru.donmai.us/posts/18446744073709551615",
        ),
        (Field::Image, "https://cdn.donmai.us/original/clipboard.png"),
    ] {
        let mut writes = 0;
        let result = c.bridge.copy_post(&scope, key, field, |text| {
            writes += 1;
            assert_eq!(text, expected);
            Ok(())
        });
        assert!(matches!(result, Ok(Reply::Done)));
        assert_eq!(writes, 1);
    }

    for (error, code) in [
        (Error::ClipboardBusy, "clipboard_busy"),
        (Error::ClipboardFailed, "clipboard_failed"),
    ] {
        let error = c
            .bridge
            .copy_post(&scope, key, Field::Id, |_| Err(error))
            .unwrap_err();
        assert_eq!(serde_json::to_value(error).unwrap(), json!({"code":code}));
    }
    let never_write = |_: &str| panic!("the clipboard was reached");
    assert!(matches!(
        c.bridge
            .copy_post(&scope, no_original, Field::Tags, never_write),
        Err(Error::ClipboardEmpty)
    ));
    assert!(matches!(
        c.bridge
            .copy_post(&scope, no_original, Field::Image, never_write),
        Err(Error::MissingOriginalUrl)
    ));
    assert!(matches!(
        c.bridge
            .copy_post("different-client:0", key, Field::Id, never_write),
        Err(Error::Stale)
    ));
    assert!(matches!(
        clipboard::validate("first\0second"),
        Err(Error::ClipboardFailed)
    ));

    c.call(json!({"op":"set_ratings","ratings":[]}))
        .await
        .unwrap();
    assert!(
        c.bridge
            .copy_post(&scope, key, Field::Id, never_write)
            .is_err()
    );
    assert!(
        c.bridge
            .copy_post(&c.scope(), key, Field::Id, never_write)
            .is_err()
    );
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn native_view_loses_access_on_rating_change_and_never_queues() {
    let c = Client::new();
    let context = c.open().await;
    let page = c.page(&context, 1).await;
    let key = page["posts"][0]["selection"].as_str().unwrap();
    let (lease, settings) = c
        .bridge
        .with_client(&c.scope(), |s| {
            let lease = s.start_view(key)?;
            let settings = s.attach("settings", Channel::new(|_| Ok(())))?;
            assert_eq!(
                s.copy_post(key, clipboard::Field::Id)?,
                u64::MAX.to_string()
            );
            Ok((lease, settings))
        })
        .unwrap();
    let aux = |v| {
        c.bridge
            .aux("settings", &settings, serde_json::from_value(v).unwrap())
            .map(|r| serde_json::to_value(r).unwrap())
    };
    let rev = aux(json!({"op":"policy","site":"danbooru"})).unwrap()["revision"].clone();
    aux(json!({"op":"change_policy","site":"danbooru","revision":rev,"ratings":[]})).unwrap();
    assert!(!lease.valid());
    assert!(
        c.bridge
            .with_client(&c.scope(), |s| s.start_view(key))
            .is_err()
    );
    assert_eq!(
        c.call(json!({"op":"jobs"})).await.unwrap()["jobs"],
        json!([])
    );
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn viewer_reloads_only_for_changed_quality() {
    let mut c = Client::new();
    let first = c.call(json!({"op":"preferences"})).await.unwrap();
    c.call(json!({"op":"edit_preferences","revision":first["preferences"]["revision"],"edit":{"kind":"welcome","site":"danbooru","theme":"A1","interface_scale":100,"ratings":["general"]}})).await.unwrap();
    let context = c.open().await;
    let page = c.page(&context, 1).await;
    let key = page["posts"][0]["selection"].as_str().unwrap();
    let (lease, settings) = c
        .bridge
        .with_client(&c.scope(), |s| {
            Ok((
                s.start_view(key)?,
                s.attach("settings", Channel::new(|_| Ok(())))?,
            ))
        })
        .unwrap();
    for (quality, pin) in [("on_demand", true), ("original", true)] {
        let rev =
            c.call(json!({"op":"preferences"})).await.unwrap()["preferences"]["revision"].clone();
        c.bridge.aux("settings",&settings,serde_json::from_value(json!({"op":"edit_preferences","revision":rev,"edit":{"kind":"viewer","viewer":{"quality":quality,"pin":pin,"swap":true}}})).unwrap()).unwrap();
        if quality == "on_demand" {
            assert!(lease.valid())
        }
    }
    assert!(!lease.valid());
    let event = c.event(|e| e["kind"] == "viewer_action").await;
    assert_eq!(event["action"], "reload");
    assert_eq!(event["selection"], key);
}
#[cfg(target_os = "linux")]
#[tokio::test]
async fn playback_commands_require_current_owner_and_closed_payload() {
    let c = Client::new();
    let context = c.open().await;
    let page = c.page(&context, 1).await;
    let key = &page["posts"][0]["selection"];
    for op in ["playback_close", "playback_bounds"] {
        let mut value = json!({"op":op,"selection":key,"revision":3});
        if op == "playback_bounds" {
            value["bounds"] =
                json!({"x":0,"y":0,"width":200,"height":120,"feed":false,"viewport":800});
        }
        assert!(c.call(value.clone()).await.is_err());
        assert!(
            c.bridge
                .aux(
                    "settings",
                    "fake",
                    serde_json::from_value(value.clone()).unwrap()
                )
                .is_err()
        );
        value["url"] = json!("file:///invalid");
        assert!(serde_json::from_value::<super::dto::Command>(value).is_err());
    }
}
#[cfg(target_os = "linux")]
#[tokio::test]
async fn playback_transfer_only_keeps_same_post_decoder() {
    let c = Client::new();
    let context = c.open().await;
    let page = c.page(&context, 1).await;
    let key = page["posts"][0]["selection"].as_str().unwrap();
    let other = page["posts"][1]["selection"].as_str().unwrap();
    c.bridge
        .with_client(&c.scope(), |s| {
            let old = s.start_view(key)?;
            let current = s.start_view(key)?;
            assert!(!old.valid() && old.media_valid() && current.media_valid());
            let next = s.start_view(other)?;
            assert!(!old.media_valid() && !current.media_valid());
            s.end_view();
            assert!(!next.media_valid());
            Ok(())
        })
        .unwrap();
}

#[test]
fn portable_profile_validation() {
    let ok = r#"{"kind":"profile","version":1,"payload":{"name":"keys","bindings":{}}}"#;
    assert!(super::portable(ok, false).is_ok());
    assert!(super::portable(ok, true).is_err());
    for bad in [
        ok.replace(":1", ":2"),
        ok.replace("{}", r#"{"feed.next":[],"feed.next":["j"]}"#),
        ok.replace("{}", r#"{"unknown":[]}"#),
        ok.replace("{}", r#"{"feed.next":["F11"]}"#),
        ok.replace("{}", r#"{},"secret":"no""#),
    ] {
        assert!(super::portable(&bad, false).is_err());
    }
}

#[test]
fn safe_details() {
    let error = Error::from(booru_core::ProviderError::Http {
        status: 503,
        retry_after: Some(std::time::Duration::from_secs(8)),
    });
    let value = serde_json::to_value(error).unwrap();
    assert_eq!(value["details"]["status"], 503);
    assert_eq!(value["details"]["retry_seconds"], 8);
    let error = Error::from(booru_core::ProviderError::RequestFailed(
        "secret-marker".into(),
    ));
    assert!(
        !serde_json::to_string(&error)
            .unwrap()
            .contains("secret-marker")
    );
}

#[tokio::test]
async fn maintenance_roles_and_arguments() {
    let c = Client::new();
    for op in [
        "inventory",
        "backup",
        "clear_cache",
        "diagnostics",
        "export_settings",
    ] {
        let input = json!({"op":"service","action":{"kind":op}});
        assert!(matches!(c.call(input).await, Err(Error::AccessDenied)));
        assert!(
            serde_json::from_value::<Command>(
                json!({"op":"service","action":{"kind":op,"path":"/tmp/forbidden"}})
            )
            .is_err()
        );
    }
}
#[test]
fn report_excludes_nested_errors_and_is_frozen() {
    let _ = Error::from(booru_core::ProviderError::RequestFailed(
        "private-marker".into(),
    ));
    let report = crate::diagnostics::report(None);
    assert!(!report.contains("private-marker"));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("report.json");
    let _ = Error::from(booru_core::ProviderError::Transport(
        booru_core::TransportKind::Timeout,
    ));
    write_exchange(&path, &report, "json").unwrap();
    assert_eq!(std::fs::read_to_string(path).unwrap(), report);
}
#[tokio::test]
async fn retry_only_visible_thumbnail_and_service_failure() {
    let mut c = Client::new();
    let context = c.open().await;
    let search = |tag: &str, revision| json!({"op":"search","context":context,"revision":revision,"tags":[tag],"page":1,"size":50});
    let error = c.call(search("service503", 1)).await.unwrap_err();
    assert_eq!(
        serde_json::to_value(error).unwrap()["details"]["status"],
        503
    );
    assert!(matches!(
        c.call(search("networkdown", 2)).await,
        Err(Error::RateLimited { .. })
    ));
    c = Client::new();
    let context = c.open().await;
    let page = c.call(json!({"op":"search","context":context,"revision":1,"tags":["networkdown"],"page":1,"size":50})).await.unwrap();
    let key = &page["posts"][0]["selection"];
    let retry = json!({"op":"retry_thumbnail","selection":key});
    assert!(matches!(
        c.call(retry.clone()).await,
        Err(Error::UnknownSelection)
    ));
    c.call(json!({"op":"visible","selections":[key],"revision":1}))
        .await
        .unwrap();
    let failure = |e: &Value| {
        e["kind"] == "thumbnails"
            && e["cards"][0]["state"]["error"]["details"]["reason"] == "network_unavailable"
    };
    c.event(failure).await;
    c.call(retry).await.unwrap();
    c.event(failure).await;
}
#[tokio::test]
async fn portable_settings_keep_styles_and_exclude_personal_data() {
    let c = Client::new();
    let profile = c
        .bridge
        .with_client(&c.scope(), |s| s.portable_settings())
        .unwrap();
    let data: Value = serde_json::from_str(&profile).unwrap();
    assert!(data.get("personalization").is_some());
    assert_eq!(data["suggestions"], true);
    for key in [
        "ratings",
        "account",
        "history",
        "default_site",
        "directory",
        "favorites",
        "rules",
        "welcome_completed",
    ] {
        assert!(data.get(key).is_none());
    }
}
#[tokio::test]
async fn maintenance_refuses_ephemeral_profile_and_guards_restart() {
    let c = Client::new();
    assert!(matches!(
        c.bridge.with_client(&c.scope(), |s| s.maintenance_ready()),
        Err(Error::Unavailable)
    ));
    c.bridge.session.get().unwrap().lock().unwrap().take();
    assert!(c.bridge.prevent_close());
}

#[tokio::test]
#[cfg(any(target_os = "linux", windows))]
async fn local_media_lists_offline_downloads_from_each_site_and_checks_rating() {
    for site in ["danbooru", "yande.re", "gelbooru"] {
        let mut c = Client::new();
        let context = c.call(json!({"op":"open","site":site})).await.unwrap();
        let page = c.page(&context["context"], 1).await;
        c.call(json!({"op":"enqueue","selection":page["posts"][0]["selection"]}))
            .await
            .unwrap();
        c.event(|e| e["jobs"][0]["state"]["status"] == "succeeded")
            .await;
        let result = c
            .call(json!({"op":"local_media_list","query":""}))
            .await
            .unwrap();
        assert_eq!(result["entries"][0]["post"]["site"], site);
        assert!(result["entries"][0]["post"]["number"].is_string());
        let row = &result["entries"][0];
        assert_eq!(row["tags"], page["posts"][0]["tags"]);
        let thumb = json!({"op":"local_media_preview","id":row["id"],"binding":row["binding"]});
        let tile = c.call(thumb.clone()).await.unwrap();
        let tile_alive = |tile: &Value| {
            let uri = format!(
                "booru-preview://localhost/media/{}",
                tile["key"].as_str().unwrap()
            );
            let request = Request::get(uri).body(vec![]).unwrap();
            let registry = c.bridge.previews.lock().unwrap();
            assert!(registry.local_grant("settings", &request).is_none());
            registry.local_grant("main", &request).is_some()
        };
        assert!(tile_alive(&tile));
        c.call(json!({"op":"local_media_release","key":tile["key"]}))
            .await
            .unwrap();
        assert!(!tile_alive(&tile));
        let tile = c.call(thumb).await.unwrap();
        assert!(
            c.call(json!({"op":"local_media_preview","id":row["id"],"binding":"stale"}))
                .await
                .is_err()
        );
        let show = json!({"op":"local_media_view","id":row["id"]});
        let image = c.call(show.clone()).await.unwrap();
        let uri = image["uri"].as_str().unwrap();
        assert_eq!(image["video"], false);
        assert!(!uri.contains(".png"));
        let next = c.call(show).await.unwrap();
        assert_ne!(next["uri"], uri);
        assert_eq!(row["status"], "ready");
        for query in [&row["name"], &row["tags"][0]["name"]] {
            let found = c
                .call(json!({"op":"local_media_list","query":query}))
                .await
                .unwrap();
            assert_eq!(found["entries"][0]["id"], row["id"]);
        }
        let settings = c
            .bridge
            .with_client(&c.scope(), |s| {
                s.attach("settings", Channel::new(|_| Ok(())))
            })
            .unwrap();
        let policy = |v| {
            c.bridge
                .aux("settings", &settings, serde_json::from_value(v).unwrap())
                .map(|r| serde_json::to_value(r).unwrap())
        };
        let rev = policy(json!({"op":"policy","site":site})).unwrap()["revision"].clone();
        policy(json!({"op":"change_policy","site":site,"revision":rev,"ratings":[]})).unwrap();
        assert!(!tile_alive(&tile));
        assert!(matches!(
            c.call(json!({"op":"local_media_view","id":row["id"]}))
                .await,
            Err(Error::AccessDenied)
        ));
        assert!(matches!(
            c.call(json!({"op":"local_media_open","id":row["id"]}))
                .await,
            Err(Error::AccessDenied)
        ));
        assert!(matches!(
            c.bridge
                .remove_media(
                    &c.scope(),
                    vec![media_target(row)],
                    true,
                    async |_, _| panic!()
                )
                .await,
            Err(Error::AccessDenied)
        ));
        let hidden = c
            .call(json!({"op":"local_media_list","query":""}))
            .await
            .unwrap();
        assert_eq!(hidden["entries"], json!([]));
    }
}

#[tokio::test]
#[cfg(any(target_os = "linux", windows))]
async fn removed_tab_commands_cannot_silently_record_private_queries() {
    let c = Client::new();
    let before = c.call(json!({"op":"resume"})).await.unwrap();
    for cmd in [
        json!({"op":"new_tab","private":true}),
        json!({"op":"draft_tab","site":"gelbooru","tags":["secret"],"private":true}),
    ] {
        assert!(matches!(c.call(cmd).await, Err(Error::InvalidArguments)));
    }
    assert_eq!(
        before["entries"],
        c.call(json!({"op":"resume"})).await.unwrap()["entries"]
    );
}

#[tokio::test]
#[cfg(any(target_os = "linux", windows))]
async fn local_media_scan_confirmation_rejects_stale_choices_and_relink_preserves_entry() {
    use std::fs;
    let mut c = Client::new();
    let page = c.page(&c.open().await, 1).await;
    c.call(json!({"op":"enqueue","selection":page["posts"][0]["selection"]}))
        .await
        .unwrap();
    c.event(|event| event["jobs"][0]["state"]["status"] == "succeeded")
        .await;
    let saved = c.bridge.with_client(&c.scope(), |s| s.saved("1")).unwrap();
    let list = json!({"op":"local_media_list","query":""});
    let root = tempfile::tempdir().unwrap();
    let old = root.path().join("архив").join("danbooru");
    fs::create_dir_all(&old).unwrap();
    let path = old.join(format!("{} (1).png", u64::MAX));
    fs::copy(&saved.path, &path).unwrap();
    let scan = || {
        let start = c.bridge.begin_media_choice(&c.scope()).unwrap();
        let client = &c;
        let folder = root.path().to_owned();
        async move {
            let r = client
                .bridge
                .local_media(
                    &client.scope(),
                    Command::LocalMediaScan,
                    Some((start, folder)),
                )
                .await
                .unwrap();
            serde_json::to_value(r).unwrap()
        }
    };
    let cancelled = scan().await;
    let key = &cancelled["candidates"][0]["key"];
    c.call(json!({"op":"local_media_discard","key":key}))
        .await
        .unwrap();
    assert!(matches!(
        c.call(json!({"op":"local_media_import","keys":[key]}))
            .await,
        Err(Error::Stale)
    ));
    let first = scan().await;
    let second = scan().await;
    assert_eq!(second["candidates"].as_array().unwrap().len(), 1);
    let add =
        |page: &Value| json!({"op":"local_media_import","keys":[page["candidates"][0]["key"]]});
    assert!(matches!(c.call(add(&first)).await, Err(Error::Stale)));
    assert_eq!(
        c.call(list.clone()).await.unwrap()["entries"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    c.call(add(&second)).await.unwrap();
    let entries = c.call(list.clone()).await.unwrap();
    let id = entries["entries"][0]["id"].clone();
    assert_eq!(entries["entries"].as_array().unwrap().len(), 2);
    let moved = root.path().join("новое имя.png");
    fs::rename(&path, &moved).unwrap();
    let choose = || {
        let start = c.bridge.begin_media_choice(&c.scope()).unwrap();
        let cmd = Command::LocalMediaRelink {
            id: id.as_str().unwrap().into(),
            key: None,
        };
        let client = &c;
        let file = moved.clone();
        async move {
            let r = client
                .bridge
                .local_media(&client.scope(), cmd, Some((start, file)))
                .await
                .unwrap();
            serde_json::to_value(r).unwrap()["candidates"][0]["key"].clone()
        }
    };
    let key = choose().await;
    assert_eq!(
        c.call(list.clone()).await.unwrap()["entries"][0]["status"],
        "missing"
    );
    c.call(json!({"op":"local_media_relink","id":id,"key":key}))
        .await
        .unwrap();
    let updated = c.call(list.clone()).await.unwrap();
    assert_eq!(updated["entries"][0]["id"], id);
    assert_eq!(updated["entries"][0]["status"], "ready");
    fs::remove_file(&moved).unwrap();
    fs::copy(&saved.path, &moved).unwrap();
    assert_eq!(
        c.call(list).await.unwrap()["entries"][0]["status"],
        "changed"
    );
    assert!(matches!(
        c.call(json!({"op":"local_media_open","id":id})).await,
        Err(Error::FileChanged)
    ));
}

#[cfg(any(target_os = "linux", windows))]
fn media_target(row: &Value) -> dto::MediaTarget {
    serde_json::from_value(json!({"id":row["id"], "binding":row["binding"]})).unwrap()
}

#[tokio::test]
#[cfg(any(target_os = "linux", windows))]
async fn local_media_removal_respects_cancellation_and_selected_copies() {
    use std::{fs, path::PathBuf};
    for site in ["danbooru", "yande.re", "gelbooru"] {
        let mut c = Client::new();
        let context = c.call(json!({"op":"open","site":site})).await.unwrap();
        let page = c.page(&context["context"], 1).await;
        for i in 1..=3 {
            c.call(json!({"op":"enqueue","selection":page["posts"][0]["selection"]}))
                .await
                .unwrap();
            c.event(|e| {
                e["jobs"].as_array().is_some_and(|jobs| {
                    jobs.len() == i && jobs.iter().all(|job| job["state"]["status"] == "succeeded")
                })
            })
            .await;
        }
        let list = json!({"op":"local_media_list","query":""});
        let rows = c.call(list.clone()).await.unwrap();
        let rows = rows["entries"].as_array().unwrap();
        assert_eq!(rows.len(), 3);
        let paths: Vec<_> = rows
            .iter()
            .map(|r| PathBuf::from(r["path"].as_str().unwrap()))
            .collect();
        let scope = c.scope();
        let targets = || rows[1..].iter().map(media_target).collect();
        let image = c
            .call(json!({"op":"local_media_view","id":rows[0]["id"]}))
            .await
            .unwrap();
        let url = image["uri"].as_str().unwrap().replace(
            "http://booru-preview.localhost",
            "booru-preview://localhost",
        );
        let request = Request::get(url).body(vec![]).unwrap();
        let preview = || {
            c.bridge
                .previews
                .lock()
                .unwrap()
                .local_grant("main", &request)
        };
        assert!(preview().is_some());
        let mut stale = media_target(&rows[0]);
        stale.binding.push('x');
        assert!(matches!(
            c.bridge
                .remove_media(&scope, vec![stale], true, async |_, _| panic!())
                .await,
            Err(Error::Stale)
        ));
        assert!(matches!(
            c.bridge
                .remove_media(
                    &scope,
                    vec![media_target(&rows[0]), media_target(&rows[0])],
                    true,
                    async |_, _| panic!()
                )
                .await,
            Err(Error::InvalidArguments)
        ));
        let cancelled = c
            .bridge
            .remove_media(&scope, targets(), true, async |_, files: Vec<PathBuf>| {
                assert_eq!(files, paths[1..]);
                false
            })
            .await
            .unwrap();
        assert!(matches!(cancelled, Reply::Done));
        assert!(preview().is_some());
        assert!(paths.iter().all(|p| p.exists()));
        c.bridge
            .remove_media(
                &scope,
                vec![media_target(&rows[0])],
                false,
                async |_, _| panic!(),
            )
            .await
            .unwrap();
        assert!(paths[0].exists());
        assert!(preview().is_none());
        assert_eq!(
            c.call(list.clone()).await.unwrap()["entries"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        let reply = c
            .bridge
            .remove_media(&scope, targets(), true, async |_, _| {
                let replaced = paths[2].with_extension("replaced");
                fs::rename(&paths[2], &replaced).unwrap();
                fs::copy(&replaced, &paths[2]).unwrap();
                true
            })
            .await
            .unwrap();
        assert_eq!(
            serde_json::to_value(reply).unwrap()["failed"],
            json!([rows[2]["id"]])
        );
        assert!(paths[0].exists());
        assert!(!paths[1].exists());
        assert!(paths[2].exists());
        let remaining = c.call(list.clone()).await.unwrap();
        assert_eq!(remaining["entries"].as_array().unwrap().len(), 1);
        assert_eq!(remaining["entries"][0]["status"], "changed");
        c.bridge
            .remove_media(
                &scope,
                vec![media_target(&rows[2])],
                false,
                async |_, _| panic!(),
            )
            .await
            .unwrap();
        assert!(paths[2].exists());
        assert_eq!(c.call(list).await.unwrap()["entries"], json!([]));
    }
}
