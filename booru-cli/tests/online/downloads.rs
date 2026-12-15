use std::{fs, io};

use super::*;
use booru_core::Rating;
use booru_storage::MetadataStore;

fn download_page(fixture: &str, media: &Media, first: &str, second: Option<&str>) -> Value {
    let mut rows: Value = serde_json::from_str(fixture).unwrap();
    let preview = if rows[0].get("preview_file_url").is_some() {
        "preview_file_url"
    } else {
        "preview_url"
    };
    for (row, path) in rows
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .zip([Some(first), second])
    {
        row[preview] = json!(format!("{}/preview", media.base));
        row["file_url"] = json!(path.map(|p| format!("{}{p}", media.base)));
    }
    rows
}

#[tokio::test]
async fn both_sites_publish_exact_files_and_metadata_only_for_current_selections() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let media = Media::start().await;
    for (site, fixture, search_url, rating, tags_field) in [
        ("yande.re", YAN_POSTS, YAN_SEARCH, Rating::Safe, "tags"),
        (
            "danbooru",
            DAN_POSTS,
            DAN_SEARCH,
            Rating::General,
            "tag_string",
        ),
    ] {
        let replay = Replay::default();
        let rows = download_page(fixture, &media, "/original.JPG", None);
        let mut hidden = rows.clone();
        hidden[0]["rating"] = json!("e");
        hidden[0]["file_url"] = json!(format!("{}/hidden", media.base));
        replay.expect(search_url, &rows.to_string());
        replay.expect(&search_url.replace("page=1", "page=2"), &hidden.to_string());
        let download = |selection| json!({"command":"download.one", "selection":selection});
        let output = run(
            &paths,
            &replay,
            &[
                json!({"command":"site.open", "site":site}),
                search(1),
                download(1),
                download(1),
                download(2),
                search(2),
                download(1),
            ],
        )
        .await;
        assert_eq!(output.reply(5)["error"]["code"], "missing_original_url");
        assert_eq!(
            output.reply(6)["result"]["posts"].as_array().unwrap().len(),
            1
        );
        assert_eq!(output.reply(7)["error"]["code"], "unknown_selection");
        let number = rows[0]["id"].as_u64().unwrap();
        for (command_id, suffix) in [(3, ""), (4, " (1)")] {
            let path = paths
                .downloads_dir()
                .join(format!("post-{site}-{number}{suffix}.jpg"));
            assert_eq!(
                output.reply(command_id)["result"],
                json!({
                    "post":{"site":site,"number":number}, "file":{"path":path,"bytes_written":8}
                })
            );
            assert_eq!(fs::read(path).unwrap(), b"original");
        }
        let post = MetadataStore::open(&paths)
            .unwrap()
            .get_post(&PostId {
                site: SiteId::new(site).unwrap(),
                number,
            })
            .unwrap()
            .unwrap();
        assert_eq!(post.rating, rating);
        assert_eq!(
            post.tags.iter().map(|t| t.as_str()).collect::<Vec<_>>(),
            rows[0][tags_field]
                .as_str()
                .unwrap()
                .split_whitespace()
                .collect::<Vec<_>>()
        );
        assert_eq!(post.download_url().unwrap(), rows[0]["file_url"]);
        assert_eq!(
            post.preview_url().unwrap(),
            format!("{}/preview", media.base)
        );
    }
    assert_eq!(*media.requests.lock().unwrap(), ["/original.JPG"; 4]);
}

#[tokio::test]
async fn queue_exposes_http_retry_delays_attempts_and_permanent_failure_at_eof() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let media = Media::start().await;
    let replay = Replay::default();
    let page = download_page(YAN_POSTS, &media, "/busy", Some("/missing"));
    replay.expect(YAN_SEARCH, &page.to_string());
    let output = run(
        &paths,
        &replay,
        &[
            json!({"command":"site.open","site":"yande.re"}),
            search(1),
            json!({"command":"queue.add","selection":1}),
            json!({"command":"queue.add","selection":2}),
        ],
    )
    .await;
    let snapshots: Vec<_> = output
        .0
        .iter()
        .filter(|line| line["event"] == "queue.changed")
        .map(|line| &line["data"]["jobs"])
        .collect();
    for attempt in [1, 2] {
        assert!(
            snapshots
                .iter()
                .any(|jobs| jobs[0]["state"] == "waiting_retry"
                    && jobs[0]["attempt"] == attempt
                    && jobs[0]["retry_after_ms"] == 2000)
        );
    }
    let jobs = snapshots.last().unwrap();
    assert_eq!(jobs[0]["state"], "succeeded");
    assert_eq!(jobs[0]["attempt"], 3);
    assert_eq!(jobs[0]["total_bytes"], Value::Null);
    assert_eq!(jobs[1]["state"], "failed");
    assert_eq!(jobs[1]["error"]["code"], "original_failed");
    assert_eq!(jobs[1]["attempt"], 1);
    let mut requests = media.requests.lock().unwrap().clone();
    requests.sort();
    assert_eq!(requests, ["/busy", "/busy", "/busy", "/missing"]);
}

// Capture each flushed JSONL record while the session is still reading commands.
struct Output {
    buffer: Vec<u8>,
    lines: mpsc::UnboundedSender<Value>,
}

impl io::Write for Output {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.buffer.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        let record = serde_json::from_slice(&self.buffer)?;
        self.buffer.clear();
        // EOF may still emit final snapshots after the driver has returned.
        let _ = self.lines.send(record);
        Ok(())
    }
}

struct Client {
    commands: mpsc::Sender<io::Result<Vec<u8>>>,
    lines: mpsc::UnboundedReceiver<Value>,
    next_id: u64,
}

impl Client {
    async fn request(&mut self, mut command: Value) -> Value {
        self.next_id += 1;
        command["id"] = json!(self.next_id);
        self.commands
            .send(Ok(serde_json::to_vec(&command).unwrap()))
            .await
            .unwrap();
        loop {
            let line = self.lines.recv().await.unwrap();
            if line["id"] == self.next_id {
                assert!(line.get("error").is_none(), "{line}");
                return line["result"].clone();
            }
        }
    }

    async fn job(&mut self, predicate: impl Fn(&Value) -> bool) -> Value {
        loop {
            let line = self.lines.recv().await.unwrap();
            if line["event"] == "queue.changed" {
                let job = &line["data"]["jobs"][0];
                if predicate(job) {
                    return job.clone();
                }
            }
        }
    }
}

async fn interact(paths: &AppPaths, replay: &Replay, drive: impl AsyncFnOnce(Client)) {
    let (commands, rx) = mpsc::channel(1);
    let (tx, lines) = mpsc::unbounded_channel();
    let session = replay.session(paths);
    let output = Output {
        buffer: Vec::new(),
        lines: tx,
    };
    let driver = async {
        let mut cli = Client {
            commands,
            lines,
            next_id: 0,
        };
        cli.request(json!({"command":"site.open","site":"yande.re"}))
            .await;
        cli.request(search(1)).await;
        let result = cli
            .request(json!({"command":"queue.add","selection":1}))
            .await;
        assert_eq!(result["job_id"], 1);
        drive(cli).await;
    };
    timeout(Duration::from_secs(8), async {
        let (result, ()) = tokio::join!(session.run(rx, output), driver);
        result.unwrap();
    })
    .await
    .unwrap();
    assert!(replay.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn queue_progress_cancel_cleanup_and_retry_survive_site_switch() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let media = Media::start().await;
    let replay = Replay::default();
    let rows = download_page(YAN_POSTS, &media, "/slow", None);
    replay.expect(YAN_SEARCH, &rows.to_string());
    interact(&paths, &replay, async |mut cli| {
        let running = cli.job(|j| j["bytes_written"] == 4).await;
        assert_eq!(running["state"], "running");
        assert_eq!(running["total_bytes"], 8);
        assert_eq!(
            cli.request(json!({"command":"queue.add","selection":1}))
                .await["job_id"],
            1
        );
        cli.request(json!({"command":"site.open","site":"danbooru"}))
            .await;
        assert_eq!(
            cli.request(json!({"command":"queue.status"})).await["jobs"][0],
            running
        );
        assert_eq!(
            cli.request(json!({"command":"queue.cancel","job_id":1}))
                .await["status"],
            "requested"
        );
        cli.job(|j| j["state"] == "cancelled").await;
        assert_eq!(fs::read_dir(paths.downloads_dir()).unwrap().count(), 0);
        assert!(!paths.metadata_file().exists());
        assert_eq!(
            cli.request(json!({"command":"queue.retry","job_id":1}))
                .await["job_id"],
            1
        );
        let done = cli.job(|j| j["state"] == "succeeded").await;
        assert_eq!(done["job_id"], 1);
        assert_eq!(done["bytes_written"], 8);
        assert_eq!(
            fs::read(done["saved_file"]["path"].as_str().unwrap()).unwrap(),
            b"original"
        );
        assert_eq!(
            cli.request(json!({"command":"queue.cancel","job_id":1}))
                .await["status"],
            "too_late"
        );
    })
    .await;
    assert_eq!(*media.requests.lock().unwrap(), ["/slow"; 2]);
}

#[tokio::test]
async fn queue_retries_initial_database_open_with_the_same_published_file() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    fs::create_dir_all(paths.metadata_file()).unwrap();
    let media = Media::start().await;
    let replay = Replay::default();
    let rows = download_page(YAN_POSTS, &media, "/original.JPG", None);
    replay.expect(YAN_SEARCH, &rows.to_string());
    interact(&paths, &replay, async |mut cli| {
        let failed = cli.job(|j| j["state"] == "failed").await;
        assert_eq!(failed["error"]["code"], "metadata_failed");
        let file = &failed["error"]["saved_file"];
        assert_eq!(file, &failed["saved_file"]);
        assert_eq!(file["bytes_written"], 8);
        assert_eq!(
            fs::read(file["path"].as_str().unwrap()).unwrap(),
            b"original"
        );
        fs::remove_dir(paths.metadata_file()).unwrap();
        assert_eq!(
            cli.request(json!({"command":"queue.retry","job_id":1}))
                .await["job_id"],
            1
        );
        let done = cli.job(|j| j["state"] == "succeeded").await;
        assert_eq!(&done["saved_file"], file);
        assert_eq!(done["attempt"], 1);
    })
    .await;
    assert_eq!(*media.requests.lock().unwrap(), ["/original.JPG"]);
    assert_eq!(fs::read_dir(paths.downloads_dir()).unwrap().count(), 1);
    let post = MetadataStore::open(&paths)
        .unwrap()
        .get_post(&PostId {
            site: SiteId::new("yande.re").unwrap(),
            number: rows[0]["id"].as_u64().unwrap(),
        })
        .unwrap()
        .unwrap();
    assert_eq!(post.download_url().unwrap(), rows[0]["file_url"]);
}

#[cfg(unix)]
#[tokio::test]
async fn non_utf8_data_path_allows_browsing_and_reports_a_command_error_before_download() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let root = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(
        root.path().join("config"),
        root.path().join(OsStr::from_bytes(b"data-\xff")),
        root.path().join("cache"),
    );
    let media = Media::start().await;
    let replay = Replay::default();
    let rows = download_page(YAN_POSTS, &media, "/original.JPG", None);
    replay.expect(YAN_SEARCH, &rows.to_string());
    let output = run(
        &paths,
        &replay,
        &[
            json!({"command":"site.open","site":"yande.re"}),
            search(1),
            json!({"command":"queue.add","selection":1}),
            json!({"command":"download.one","selection":1}),
            json!({"command":"queue.status"}),
        ],
    )
    .await;
    assert_eq!(output.reply(3)["error"]["code"], "file_failed");
    assert_eq!(output.reply(4)["error"]["code"], "file_failed");
    assert_eq!(output.reply(5)["result"], json!({"jobs":[]}));
    assert!(media.requests.lock().unwrap().is_empty());
    assert!(!paths.data_dir().exists());
}
