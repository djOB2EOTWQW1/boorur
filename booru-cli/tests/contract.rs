// These subprocesses isolate their profiles using Linux's XDG directories.
#![cfg(all(feature = "offline", target_os = "linux"))]

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc,
    time::Duration,
};

use booru_core::{Post, PostId, Rating, SiteId, Tag};
use booru_storage::{AppPaths, CacheKey, CachePolicy, CacheStore, MetadataStore};
use serde_json::{Value, json};
use tempfile::{TempDir, tempdir};

struct Client {
    root: TempDir,
    child: Child,
    input: Option<ChildStdin>,
    lines: mpsc::Receiver<String>,
    events: Vec<Value>,
    id: u64,
}

impl Client {
    fn start(config: Option<&str>) -> Self {
        let root = tempdir().unwrap();
        let base = root.path();
        if let Some(config) = config {
            let dir = base.join("config/boorur");
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("config.json"), config).unwrap();
        }
        let mut child = Command::new(env!("CARGO_BIN_EXE_booru-cli"))
            .arg("session")
            .env("XDG_CONFIG_HOME", base.join("config"))
            .env("XDG_DATA_HOME", base.join("data"))
            .env("XDG_CACHE_HOME", base.join("cache"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let (send, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                if send.send(line.unwrap()).is_err() {
                    break;
                }
            }
        });
        Self {
            root,
            child,
            input,
            lines,
            events: Vec::new(),
            id: 0,
        }
    }

    fn paths(&self) -> AppPaths {
        let root = self.root.path();
        AppPaths::new(
            root.join("config/boorur"),
            root.join("data/boorur/offline"),
            root.join("cache/boorur/offline"),
        )
    }

    fn write(&mut self, line: &[u8]) {
        let stdin = self.input.as_mut().unwrap();
        stdin.write_all(line).unwrap();
        stdin.write_all(b"\n").unwrap();
        stdin.flush().unwrap();
    }

    fn read(&mut self) -> Value {
        let line = self
            .lines
            .recv_timeout(Duration::from_secs(8))
            .expect("timely CLI output");
        let value: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(value["version"], 1);
        value
    }

    fn request(&mut self, mut command: Value) -> Value {
        self.id += 1;
        command["id"] = json!(self.id);
        self.write(&serde_json::to_vec(&command).unwrap());
        loop {
            let value = self.read();
            if value.get("event").is_some() {
                self.events.push(value);
            } else {
                assert_eq!(value["id"], self.id);
                assert_ne!(value.get("result").is_some(), value.get("error").is_some());
                return value;
            }
        }
    }

    fn ok(&mut self, command: Value) -> Value {
        let reply = self.request(command);
        reply
            .get("result")
            .unwrap_or_else(|| panic!("expected success: {reply}"))
            .clone()
    }

    fn error(&mut self, command: Value, code: &str) -> Value {
        let reply = self.request(command);
        assert_eq!(reply["error"]["code"], code, "{reply}");
        reply["error"].clone()
    }

    fn event(&mut self, predicate: impl Fn(&Value) -> bool) -> Value {
        loop {
            if let Some(index) = self.events.iter().position(&predicate) {
                return self.events.remove(index);
            }
            let value = self.read();
            assert!(value["event"].is_string(), "{value}");
            self.events.push(value);
        }
    }

    fn search(&mut self, page: u32, size: u32) -> Value {
        self.ok(json!({"command":"posts.search","tags":["sky"],"page":page,"size":size}))
    }

    fn finish(&mut self) {
        self.input.take();
        loop {
            match self.lines.recv_timeout(Duration::from_secs(8)) {
                Ok(line) => {
                    let event: Value = serde_json::from_str(&line).unwrap();
                    assert!(event["event"].is_string(), "unexpected extra reply {line}");
                    self.events.push(event);
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(error) => panic!("session did not exit on EOF: {error}"),
            }
        }
        assert!(self.child.wait().unwrap().success());
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn malformed_lines_are_recoverable_and_requests_keep_their_ids() {
    let mut cli = Client::start(None);
    for line in [b"{".as_slice(), &[0xff]] {
        cli.write(line);
        let reply = cli.read();
        assert_eq!(reply["id"], Value::Null);
        assert_eq!(reply["error"]["code"], "invalid_json");
    }
    cli.write(br#"{"id":"a","command":"ratings.get"}"#);
    assert_eq!(
        cli.read(),
        json!({"id":"a","version":1,"result":{"ratings":"default"}})
    );
    cli.write(b"{}");
    assert_eq!(cli.read()["error"]["code"], "invalid_request");
    cli.error(json!({"command":"unrecognized"}), "unknown_command");
    cli.error(
        json!({"command":"ratings.get","extra":false}),
        "invalid_arguments",
    );
    cli.error(
        json!({"command":"ratings.get","version":2}),
        "unsupported_version",
    );
    cli.error(
        json!({"command":"posts.search","tags":[],"page":0,"size":1}),
        "invalid_arguments",
    );
    cli.error(
        json!({"command":"posts.search","tags":[],"page":1,"size":1}),
        "site_required",
    );
    cli.error(
        json!({"command":"site.open","site":"other"}),
        "unknown_site",
    );
    cli.finish();
}

#[test]
fn suggestions_pages_ratings_and_selection_lifetime() {
    let mut cli = Client::start(Some(r#"{"ratings":["explicit"]}"#));
    assert_eq!(
        cli.ok(json!({"command":"ratings.get"}))["ratings"],
        json!(["explicit"])
    );
    cli.ok(json!({"command":"site.open","site":"danbooru"}));
    assert_eq!(cli.search(1, 4)["posts"][0]["post"]["number"], 102);
    cli.ok(json!({"command":"ratings.set","ratings":"default"}));
    let tags = cli.ok(json!({"command":"tags.suggest","prefix":"sk"}));
    assert_eq!(tags["suggestions"], json!([{"name":"sky","post_count":3}]));
    let page = cli.ok(
        json!({"command":"posts.search","tags":[tags["suggestions"][0]["name"]],"page":1,"size":4}),
    );
    let posts = page["posts"].as_array().unwrap();
    assert_eq!(
        posts
            .iter()
            .map(|p| p["post"]["number"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        [101, 104]
    );
    assert_eq!(
        page["skipped"],
        json!([{"number":103,"reason":"unknown_rating","rating_code":"?"}])
    );
    assert_eq!(page["has_next"], false);
    assert_eq!(posts[0]["rating"], "general");
    cli.error(
        json!({"command":"posts.search","tags":["a","b","c"],"page":1,"size":1}),
        "limit_exceeded",
    );
    cli.error(
        json!({"command":"download.one","selection":posts[1]["selection"]}),
        "missing_original_url",
    );
    let empty = cli.search(2, 1);
    assert_eq!(empty, json!({"posts":[],"skipped":[],"has_next":true}));
    cli.error(
        json!({"command":"queue.add","selection":posts[0]["selection"]}),
        "unknown_selection",
    );
    let selected = cli.search(1, 1)["posts"][0]["selection"].clone();
    cli.ok(json!({"command":"ratings.set","ratings":[]}));
    cli.error(
        json!({"command":"download.one","selection":selected}),
        "unknown_selection",
    );
    assert_eq!(
        cli.search(1, 1),
        json!({"posts":[],"skipped":[],"has_next":false})
    );
    cli.ok(json!({"command":"site.open","site":"yande.re"}));
    cli.ok(json!({"command":"ratings.set","ratings":"default"}));
    assert_eq!(cli.search(1, 1)["posts"][0]["rating"], "safe");
    cli.finish();
    assert_eq!(
        fs::read_to_string(cli.paths().config_file()).unwrap(),
        r#"{"ratings":["explicit"]}"#
    );
}

fn post_id(number: u64) -> PostId {
    PostId {
        site: SiteId::new("yande.re").unwrap(),
        number,
    }
}

#[test]
fn offline_smoke() {
    let mut cli = Client::start(Some(r#"{"ratings":["explicit"]}"#));
    let ratings = cli.ok(json!({"command":"ratings.get"}));
    assert_eq!(ratings["ratings"], json!(["explicit"]));
    cli.ok(json!({"command":"site.open","site":"yande.re"}));

    let suggestions = cli.ok(json!({"command":"tags.suggest","prefix":"sk"}));
    let tag = suggestions["suggestions"][0]["name"].as_str().unwrap();
    assert_eq!(tag, "sky");
    let page = cli.ok(json!({"command":"posts.search","tags":[tag],"page":1,"size":4}));
    let posts = page["posts"].as_array().unwrap();
    assert_eq!(posts.len(), 1, "{page}");
    let post = &posts[0]["post"];
    assert_eq!(*post, json!({"site":"yande.re","number":102}));
    assert_eq!(posts[0]["rating"], "explicit");
    let selection = posts[0]["selection"].as_u64().unwrap();

    cli.ok(json!({"command":"thumbnails.visible","selections":[selection]}));
    let ready = cli.event(|event| {
        event["event"] == "thumbnails.changed" && event["data"]["cards"][0]["state"] == "ready"
    });
    let card = &ready["data"]["cards"][0];
    assert_eq!(&card["post"], post);
    assert_eq!(card["cache_errors"], json!([]));

    let added = cli.ok(json!({"command":"queue.add","selection":selection}));
    let job_id = added["job_id"].as_u64().unwrap();
    let completed = cli.event(|event| {
        event["event"] == "queue.changed" && event["data"]["jobs"][0]["state"] == "succeeded"
    });
    let job = &completed["data"]["jobs"][0];
    assert_eq!(job["job_id"], job_id);
    assert_eq!(&job["post"], post);
    cli.finish();

    let paths = cli.paths();
    let saved = &job["saved_file"];
    let file = Path::new(saved["path"].as_str().unwrap());
    assert_eq!(file, paths.downloads_dir().join("post-yande.re-102.bin"));
    assert_eq!(fs::read_dir(paths.downloads_dir()).unwrap().count(), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let reference = paths.downloads_dir().join("reference");
        let ordinary = fs::File::create(reference).unwrap().metadata().unwrap();
        assert_eq!(
            fs::metadata(file).unwrap().mode() & 0o777,
            ordinary.mode() & 0o777
        );
    }
    let bytes = fs::read(file).unwrap();
    assert_eq!(bytes, b"offline original\n");
    assert_eq!(saved["bytes_written"], bytes.len());

    assert!(paths.cache_file().is_file());
    assert!(paths.metadata_file().is_file());
    let id = post_id(102);
    let filtered = post_id(101);
    let preview_url = "local:hidden-preview";
    let mut cache = CacheStore::open(&paths, CachePolicy::default()).unwrap();
    let preview = cache
        .get(CacheKey::Thumbnail {
            post: &id,
            preview_url,
        })
        .unwrap()
        .unwrap();
    assert_eq!(preview, preview_url.as_bytes());
    assert_eq!(card["size"], preview.len());
    assert!(
        cache
            .get(CacheKey::Thumbnail {
                post: &filtered,
                preview_url: "local:preview"
            })
            .unwrap()
            .is_none()
    );

    let mut metadata = MetadataStore::open(&paths).unwrap();
    let stored = metadata.get_post(&id).unwrap().unwrap();
    let expected = Post::new(
        id,
        vec![Tag::new(tag).unwrap()],
        Rating::Explicit,
        Some(preview_url.into()),
        Some("local:hidden-original".into()),
    );
    assert_eq!(stored, expected);
    assert!(metadata.get_post(&filtered).unwrap().is_none());
}

#[test]
fn visible_thumbnails_and_published_original_match_local_storage() {
    let mut cli = Client::start(None);
    cli.ok(json!({"command":"site.open","site":"yande.re"}));
    let page = cli.search(1, 4);
    let posts = page["posts"].as_array().unwrap();
    let paths = cli.paths();
    let mut cache = CacheStore::open(&paths, CachePolicy::default()).unwrap();
    let post = post_id(101);
    let key = CacheKey::Thumbnail {
        post: &post,
        preview_url: "local:preview",
    };
    assert!(cache.get(key).unwrap().is_none());
    cli.ok(json!({"command":"thumbnails.visible","selections":[posts[1]["selection"],posts[0]["selection"]]}));
    let ready = cli.event(|e| e["data"]["cards"][1]["state"] == "ready");
    let cards = &ready["data"]["cards"];
    assert_eq!(cards[0]["state"], "missing_preview");
    assert_eq!(cards[1]["cache_errors"], json!([]));
    let bytes = cache.get(key).unwrap().unwrap();
    assert_eq!(cards[1]["size"], bytes.len());
    assert!(
        cache
            .get(CacheKey::Thumbnail {
                post: &post_id(102),
                preview_url: "local:hidden-preview"
            })
            .unwrap()
            .is_none()
    );
    cli.ok(json!({"command":"thumbnails.visible","selections":[]}));
    cli.event(|e| e["data"]["cards"] == json!([]));
    let download = cli.ok(json!({"command":"download.one","selection":posts[0]["selection"]}));
    let file = Path::new(download["file"]["path"].as_str().unwrap());
    assert!(file.starts_with(paths.downloads_dir()));
    let bytes = fs::read(file).unwrap();
    assert_eq!(bytes, b"offline original\n");
    assert_eq!(download["file"]["bytes_written"], bytes.len());
    assert_eq!(download["post"], json!({"site":"yande.re","number":101}));
    cli.finish();
    assert_eq!(
        MetadataStore::open(&paths)
            .unwrap()
            .get_post(&post)
            .unwrap()
            .unwrap()
            .id,
        post
    );
}

#[test]
fn active_queue_accepts_commands_and_survives_site_switch_and_eof() {
    let mut cli = Client::start(None);
    cli.ok(json!({"command":"site.open","site":"yande.re"}));
    let selected = cli.search(1, 1)["posts"][0]["selection"].clone();
    let add = json!({"command":"queue.add","selection":selected});
    let id = cli.ok(add.clone())["job_id"].clone();
    let progress = cli.event(|e| {
        let job = &e["data"]["jobs"][0];
        job["state"] == "running" && job["bytes_written"].as_u64().unwrap_or(0) > 0
    });
    let job = &progress["data"]["jobs"][0];
    assert_eq!(job["job_id"], id);
    assert_eq!(job["attempt"], 1);
    assert!(job["bytes_written"].as_u64() < job["total_bytes"].as_u64());
    assert_eq!(cli.ok(add)["job_id"], id);
    cli.ok(json!({"command":"site.open","site":"danbooru"}));
    cli.error(
        json!({"command":"download.one","selection":selected}),
        "unknown_selection",
    );
    assert_eq!(
        cli.ok(json!({"command":"queue.status"}))["jobs"][0]["state"],
        "running"
    );
    cli.error(
        json!({"command":"queue.retry","job_id":id}),
        "invalid_job_state",
    );
    let cancel = cli.ok(json!({"command":"queue.cancel","job_id":id}));
    assert_eq!(cancel["status"], "requested");
    cli.event(|e| e["data"]["jobs"][0]["state"] == "cancelled");
    assert_eq!(
        fs::read_dir(cli.paths().downloads_dir()).unwrap().count(),
        0
    );
    cli.error(json!({"command":"queue.cancel","job_id":0}), "unknown_job");
    assert_eq!(
        cli.ok(json!({"command":"queue.retry","job_id":id}))["job_id"],
        id
    );
    cli.finish();
    let job = &cli.events.last().unwrap()["data"]["jobs"][0];
    assert_eq!(job["state"], "succeeded");
    assert_eq!(job["job_id"], id);
    assert_eq!(job["post"]["site"], "yande.re");
    assert_eq!(
        fs::read(job["saved_file"]["path"].as_str().unwrap()).unwrap(),
        b"offline original\n"
    );
}

#[test]
fn metadata_failure_preserves_the_published_file_in_the_error() {
    let mut cli = Client::start(None);
    cli.ok(json!({"command":"site.open","site":"yande.re"}));
    let selection = cli.search(1, 1)["posts"][0]["selection"].clone();
    // Prevent SQLite from creating its rollback journal in this temporary database.
    fs::create_dir(cli.paths().data_dir().join("metadata.sqlite3-journal")).unwrap();
    let error = cli.error(
        json!({"command":"download.one","selection":selection}),
        "metadata_failed",
    );
    let message = error["message"].as_str().unwrap();
    assert!(!message.contains(error["saved_file"]["path"].as_str().unwrap()));
    assert!(message.contains("metadata"));
    let bytes = fs::read(error["saved_file"]["path"].as_str().unwrap()).unwrap();
    assert_eq!(bytes, b"offline original\n");
    assert_eq!(error["saved_file"]["bytes_written"], bytes.len());
    cli.finish();
}
