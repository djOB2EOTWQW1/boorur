//! Exercise the online JSONL loop with the normal adapters, HTTP media sources
//! and SQLite store. Only the API transport replays recorded responses.
use super::*;
use crate::session::Session;

#[path = "downloads.rs"]
mod downloads;
use std::{collections::VecDeque, sync::Mutex, time::Duration};

use async_trait::async_trait;
use booru_api::{danbooru::DanbooruTransport, yandere::YandereTransport};
use booru_core::{PostId, ProviderError, SiteId};
use booru_storage::CacheKey;
use reqwest::{Response, Url};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    sync::mpsc,
    time::timeout,
};

const DAN_POSTS: &str = include_str!("../../../booru-api/tests/fixtures/danbooru/posts.json");
const DAN_TAGS: &str = include_str!("../../../booru-api/tests/fixtures/danbooru/tags.json");
const YAN_POSTS: &str = include_str!("../../../booru-api/tests/fixtures/yandere/posts.json");
const YAN_TAGS: &str = include_str!("../../../booru-api/tests/fixtures/yandere/tags.json");

#[derive(Clone, Default)]
struct Replay(Arc<Mutex<VecDeque<(String, String)>>>);

impl Replay {
    fn expect(&self, url: &str, body: &str) {
        self.0.lock().unwrap().push_back((url.into(), body.into()));
    }

    fn respond(&self, url: Url) -> Result<Response, ProviderError> {
        let (expected, body) = self
            .0
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| panic!("unexpected API request {url}"));
        assert_eq!(url.as_str(), expected);
        Ok(http::Response::new(body).into())
    }

    fn session(&self, paths: &AppPaths) -> Session {
        let replay = self.clone();
        with_providers(paths, move |site| match site {
            "yande.re" => Ok(Arc::new(YandereProvider::with_transport(replay.clone()))),
            "danbooru" => Ok(Arc::new(DanbooruProvider::with_transport(replay.clone()))),
            _ => panic!("unexpected site {site}"),
        })
        .map(Session::new)
        .unwrap()
    }
}

#[async_trait]
impl YandereTransport for Replay {
    async fn get_response(&self, url: Url) -> Result<Response, ProviderError> {
        self.respond(url)
    }
}

#[async_trait]
impl DanbooruTransport for Replay {
    async fn get_response(&self, url: Url) -> Result<Response, ProviderError> {
        self.respond(url)
    }
}

struct Transcript(Vec<Value>);

impl Transcript {
    fn reply(&self, id: u64) -> &Value {
        let mut replies = self.0.iter().filter(|v| v["id"] == id);
        let reply = replies.next().unwrap();
        assert!(replies.next().is_none());
        reply
    }

    fn cards(&self) -> &Value {
        let last = self
            .0
            .iter()
            .rev()
            .find(|v| v["event"] == "thumbnails.changed")
            .unwrap();
        &last["data"]["cards"]
    }
}

async fn run(paths: &AppPaths, replay: &Replay, commands: &[Value]) -> Transcript {
    let session = replay.session(paths);
    let (tx, rx) = mpsc::channel(commands.len());
    for (n, mut command) in commands.iter().cloned().enumerate() {
        command["id"] = json!(n + 1);
        tx.try_send(Ok(serde_json::to_vec(&command).unwrap()))
            .unwrap();
    }
    drop(tx);
    let mut output = Vec::new();
    // Some transcripts include two real Retry-After delays on shared CI runners.
    timeout(Duration::from_secs(15), session.run(rx, &mut output))
        .await
        .unwrap()
        .unwrap();
    assert!(replay.0.lock().unwrap().is_empty());
    let lines: Vec<Value> = serde_json::Deserializer::from_slice(&output)
        .into_iter()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(lines.iter().all(|l| l["version"] == 1));
    Transcript(lines)
}

fn search(page: u32) -> Value {
    json!({"command":"posts.search", "tags":["landscape"], "page":page, "size":2})
}

const DAN_SEARCH: &str =
    "https://danbooru.donmai.us/posts.json?tags=landscape+rating%3Ag&page=1&limit=2";
const YAN_SEARCH: &str = "https://yande.re/post.json?tags=landscape+rating%3As&page=1&limit=2&api_version=2&include_tags=1";

fn paths(root: &std::path::Path) -> AppPaths {
    AppPaths::new(root.join("config"), root.join("data"), root.join("cache"))
}

#[tokio::test]
async fn suggestions_search_and_selection_follow_the_site_and_ratings() {
    let root = tempfile::tempdir().unwrap();
    let media = Media::start().await;
    let yande = media.page(Some("/one"), "s");
    let mut dan: Value = serde_json::from_str(DAN_POSTS).unwrap();
    for row in dan.as_array_mut().unwrap() {
        row["preview_file_url"] = json!(format!("{}/other", media.base));
        row["file_url"] = json!(format!("{}/original", media.base));
    }
    let replay = Replay::default();
    replay.expect(
        "https://yande.re/tag.json?name=landsc*&order=count&limit=1",
        YAN_TAGS,
    );
    replay.expect(YAN_SEARCH, &yande);
    replay.expect("https://danbooru.donmai.us/tags.json?search%5Bname_matches%5D=landsc*&search%5Border%5D=count&limit=1", DAN_TAGS);
    replay.expect(DAN_SEARCH, &dan.to_string());
    // Keep source-page size and order while exercising an unexpected server rating.
    let mut mixed = dan.clone();
    mixed[0]["rating"] = json!("e");
    mixed[1]["rating"] = json!("?");
    replay.expect(&DAN_SEARCH.replace("page=1", "page=2"), &mixed.to_string());

    replay.expect(DAN_SEARCH, &dan.to_string());
    let suggest = json!({"command":"tags.suggest","prefix":"landsc","limit":1});
    let visible = |id| json!({"command":"thumbnails.visible","selections":[id]});
    let output = run(
        &paths(root.path()),
        &replay,
        &[
            json!({"command":"site.open","site":"yande.re"}),
            json!({"command":"tags.suggest","prefix":"空"}),
            suggest.clone(),
            suggest.clone(),
            search(1),
            json!({"command":"site.open","site":"danbooru"}),
            visible(1),
            suggest,
            search(1),
            json!({"command":"posts.search","tags":["a","b","c"],"size":2,"page":1}),
            search(2),
            visible(3),
            search(1),
            json!({"command":"ratings.set","ratings":[]}),
            visible(5),
            search(1),
        ],
    )
    .await;
    assert!(media.requests.lock().unwrap().is_empty());
    assert_eq!(output.reply(2)["result"]["suggestions"], json!([]));
    let first = &output.reply(3)["result"]["suggestions"];
    assert_eq!(first, &json!([{"name":"landscape","post_count":6786}]));
    assert_eq!(output.reply(4)["result"]["suggestions"], *first);
    assert_eq!(
        output.reply(8)["result"]["suggestions"],
        json!([{"name":"landscape","post_count":10707}])
    );
    for (id, rating, numbers) in [
        (5, "safe", [1273228, 1273128]),
        (9, "general", [12763342, 12763331]),
    ] {
        let page = &output.reply(id)["result"];
        assert_eq!(page["has_next"], true);
        let posts = page["posts"].as_array().unwrap();
        assert_eq!(posts.len(), numbers.len());
        for (post, number) in posts.iter().zip(numbers) {
            assert_eq!(post["rating"], rating);
            assert_eq!(post["post"]["number"], number);
        }
    }
    for id in [7, 12, 15] {
        assert_eq!(output.reply(id)["error"]["code"], "unknown_selection");
    }
    assert_eq!(output.reply(10)["error"]["code"], "limit_exceeded");
    assert_eq!(
        output.reply(11)["result"],
        json!({"posts":[],"has_next":true,"skipped":[{"number":12763331,"reason":"unknown_rating","rating_code":"?"}]})
    );
    assert_eq!(
        output.reply(16)["result"],
        json!({"posts":[],"has_next":false,"skipped":[]})
    );
}

// Every URL in a media test points here, including hidden previews and originals.
struct Media {
    base: String,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Media {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let mut stream = BufReader::new(stream);
                let mut line = String::new();
                stream.read_line(&mut line).await.unwrap();
                let path = line.split_whitespace().nth(1).unwrap().to_owned();
                loop {
                    line.clear();
                    if stream.read_line(&mut line).await.unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                }
                let attempt = {
                    let mut requests = log.lock().unwrap();
                    requests.push(path.clone());
                    requests.iter().filter(|p| **p == path).count()
                };
                tokio::spawn(async move {
                    let response = match (path.as_str(), attempt) {
                        ("/one", _) => "HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\npreview A",
                        ("/two", _) => {
                            "HTTP/1.1 200 OK\r\nContent-Length: 15\r\n\r\nupdated preview"
                        }
                        ("/slow", 1) => {
                            stream
                                .get_mut()
                                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\npart")
                                .await
                                .unwrap();
                            // The remaining body is gated on cancellation closing the connection.
                            let mut end = String::new();
                            assert_eq!(stream.read_line(&mut end).await.unwrap(), 0);
                            return;
                        }
                        ("/busy", 1) => {
                            "HTTP/1.1 429 Too Many Requests\r\nConnection: close\r\nRetry-After: 2\r\nContent-Length: 0\r\n\r\n"
                        }
                        ("/busy", 2) => {
                            "HTTP/1.1 503 Service Unavailable\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
                        }
                        ("/slow" | "/busy" | "/original.JPG", _) => {
                            "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\noriginal"
                        }
                        _ => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n",
                    };
                    stream
                        .get_mut()
                        .write_all(response.as_bytes())
                        .await
                        .unwrap();
                });
            }
        });
        Self { base, requests }
    }

    fn page(&self, first: Option<&str>, second_rating: &str) -> String {
        let mut rows: Value = serde_json::from_str(YAN_POSTS).unwrap();
        rows[0]["preview_url"] = json!(first.map(|p| format!("{}{p}", self.base)));
        rows[1]["preview_url"] = json!(format!("{}/other", self.base));
        rows[1]["rating"] = json!(second_rating);
        for row in rows.as_array_mut().unwrap() {
            row["file_url"] = json!(format!("{}/original", self.base));
        }
        rows.to_string()
    }
}

#[tokio::test]
async fn only_visible_previews_are_requested_and_reopened_cache_checks_the_url() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let media = Media::start().await;
    let replay = Replay::default();
    let mut commands = vec![json!({"command":"site.open","site":"yande.re"}), search(1)];
    replay.expect(YAN_SEARCH, &media.page(Some("/one"), "e"));
    let output = run(&paths, &replay, &commands).await;
    assert_eq!(
        output.reply(2)["result"]["posts"].as_array().unwrap().len(),
        1
    );
    assert!(media.requests.lock().unwrap().is_empty());

    commands.push(json!({"command":"thumbnails.visible","selections":[1]}));
    for (path, body, requests) in [
        ("/one", "preview A", 1),
        ("/one", "preview A", 1),
        ("/two", "updated preview", 2),
    ] {
        replay.expect(YAN_SEARCH, &media.page(Some(path), "s"));
        let output = run(&paths, &replay, &commands).await;
        assert_eq!(output.reply(3)["result"], json!({}));
        let cards = output.cards().as_array().unwrap();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0]["state"], "ready");
        assert_eq!(cards[0]["size"], body.len());
        assert_eq!(cards[0]["cache_errors"], json!([]));
        assert_eq!(media.requests.lock().unwrap().len(), requests);
        let id = PostId {
            site: SiteId::new("yande.re").unwrap(),
            number: 1273228,
        };
        let stored = CacheStore::open(&paths, CachePolicy::default())
            .unwrap()
            .get(CacheKey::Thumbnail {
                post: &id,
                preview_url: &format!("{}{path}", media.base),
            })
            .unwrap()
            .unwrap();
        assert_eq!(stored, body.as_bytes());
    }
    assert_eq!(*media.requests.lock().unwrap(), ["/one", "/two"]);
}

#[tokio::test]
async fn eof_reports_missing_failed_and_cache_write_errors() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let media = Media::start().await;
    let replay = Replay::default();
    let commands = [
        json!({"command":"site.open","site":"yande.re"}),
        search(1),
        json!({"command":"thumbnails.visible","selections":[1,2]}),
    ];
    replay.expect(YAN_SEARCH, &media.page(None, "s"));
    let output = run(&paths, &replay, &commands).await;
    let cards = output.cards();
    assert_eq!(cards[0]["state"], "missing_preview");
    assert_eq!(cards[1]["state"], "failed");
    assert_eq!(cards[1]["error"]["code"], "thumbnail_failed");
    assert_eq!(*media.requests.lock().unwrap(), ["/other"]);

    rusqlite::Connection::open(paths.cache_file()).unwrap().execute_batch(
        "CREATE TRIGGER reject_insert BEFORE INSERT ON cache_entries BEGIN SELECT RAISE(FAIL, 'test write failure'); END"
    ).unwrap();
    replay.expect(YAN_SEARCH, &media.page(Some("/one"), "e"));
    let output = run(
        &paths,
        &replay,
        &[
            commands[0].clone(),
            search(1),
            json!({"command":"thumbnails.visible","selections":[1]}),
        ],
    )
    .await;
    let card = &output.cards()[0];
    assert_eq!(card["state"], "ready");
    assert_eq!(card["size"], 9);
    let message = card["cache_errors"][0].as_str().unwrap();
    assert!(message.contains("SQLite"));
    assert!(!message.contains("test write failure"));
    assert_eq!(*media.requests.lock().unwrap(), ["/other", "/one"]);
}
