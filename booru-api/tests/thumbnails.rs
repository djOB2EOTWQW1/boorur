use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use booru_api::danbooru::{DanbooruProvider, DanbooruTransport};
use booru_api::thumbnails::HttpThumbnailSource;
use booru_core::{
    MAX_THUMBNAIL_BYTES, PageRequest, Post, PostId, ProviderError, Rating, SearchQuery, SiteId,
    ThumbnailCache, ThumbnailCacheError, ThumbnailError, ThumbnailRequest, ThumbnailSession,
    ThumbnailSource, ThumbnailState, search_posts,
};
use reqwest::{Response, Url};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::time::timeout;

async fn listener() -> (TcpListener, String) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    (listener, base)
}

async fn accept(listener: &TcpListener, path: &str) -> TcpStream {
    let (stream, _) = listener.accept().await.unwrap();
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).await.unwrap();
    assert_eq!(line, format!("GET /{path} HTTP/1.1\r\n"));
    let mut headers = String::new();
    loop {
        line.clear();
        assert_ne!(reader.read_line(&mut line).await.unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        headers.push_str(&line.to_ascii_lowercase());
    }
    assert!(headers.contains("user-agent: boorur/"));
    assert!(!headers.contains("authorization:"));
    reader.into_inner()
}

#[derive(Default)]
struct Cache {
    reads: Mutex<Vec<PostId>>,
    writes: Mutex<Vec<Vec<u8>>>,
}

#[async_trait]
impl ThumbnailCache for Cache {
    async fn get(&self, r: &ThumbnailRequest) -> Result<Option<Vec<u8>>, ThumbnailCacheError> {
        self.reads.lock().unwrap().push(r.post().clone());
        Ok(None)
    }
    async fn put(&self, _: &ThumbnailRequest, bytes: Arc<[u8]>) -> Result<(), ThumbnailCacheError> {
        self.writes.lock().unwrap().push(bytes.to_vec());
        Ok(())
    }
}

fn post(id: u64, url: String) -> Post {
    Post::new(
        PostId {
            site: SiteId::new("one").unwrap(),
            number: id,
        },
        vec![],
        Rating::General,
        Some(url),
        None,
    )
}

#[tokio::test]
async fn leaving_during_http_body_read_disconnects_and_the_next_card_loads() {
    let (listener, base) = listener().await;
    let (started, reading) = oneshot::channel();
    let server = tokio::spawn(async move {
        let mut slow = accept(&listener, "slow").await;
        slow.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nprefix")
            .await
            .unwrap();
        started.send(()).unwrap();
        assert_eq!(slow.read(&mut [0]).await.unwrap(), 0);
        let mut next = accept(&listener, "next").await;
        next.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
            .await
            .unwrap();
    });
    let cache = Arc::new(Cache::default());
    let mut session = ThumbnailSession::with_limit(
        Arc::new(HttpThumbnailSource::new().unwrap()),
        cache.clone(),
        1.try_into().unwrap(),
    );
    let mut view = session.subscribe();
    let posts = [
        post(1, format!("{base}/slow")),
        post(2, format!("{base}/next")),
    ];
    session.set_visible(&posts);
    timeout(Duration::from_secs(3), reading)
        .await
        .unwrap()
        .unwrap();
    session.set_visible(&posts[1..]);
    timeout(Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap();
    timeout(
        Duration::from_secs(3),
        view.wait_for(|v| matches!(v[0].state, ThumbnailState::Ready(_))),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(cache.writes.lock().unwrap().as_slice(), [b"ok"]);
}

async fn response(headers: &str, body: &[u8]) -> Result<Vec<u8>, ThumbnailError> {
    let (listener, base) = listener().await;
    let serve = async {
        let mut stream = accept(&listener, "image").await;
        stream.write_all(headers.as_bytes()).await.unwrap();
        stream.write_all(body).await.unwrap();
    };
    let source = HttpThumbnailSource::new().unwrap();
    let url = format!("{base}/image");
    let (result, ()) = timeout(Duration::from_secs(5), async {
        tokio::join!(source.fetch(&url), serve)
    })
    .await
    .unwrap();
    result
}

#[tokio::test]
async fn http_errors_truncated_empty_and_partial_bodies_are_rejected() {
    assert_eq!(
        response("HTTP/1.1 404 Not Found\r\nContent-Length: 1\r\n\r\n", b"x").await,
        Err(ThumbnailError::HttpStatus(404))
    );
    assert_eq!(
        response(
            "HTTP/1.1 206 Partial Content\r\nContent-Length: 1\r\n\r\n",
            b"x"
        )
        .await,
        Err(ThumbnailError::HttpStatus(206))
    );
    assert_eq!(
        response("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n", b"").await,
        Err(ThumbnailError::Empty)
    );
    assert!(matches!(
        response("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n", b"x").await,
        Err(ThumbnailError::Transport(_))
    ));
}

#[tokio::test]
async fn size_limit_accepts_exact_boundary_and_checks_chunks_without_content_length() {
    let header = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n";
    let mut chunk = format!("{MAX_THUMBNAIL_BYTES:x}\r\n").into_bytes();
    chunk.resize(chunk.len() + MAX_THUMBNAIL_BYTES, b'x');
    chunk.extend_from_slice(b"\r\n");
    let end = chunk.len();
    chunk.extend_from_slice(b"0\r\n\r\n");
    assert_eq!(
        response(header, &chunk).await.unwrap().len(),
        MAX_THUMBNAIL_BYTES
    );
    chunk.truncate(end);
    chunk.extend_from_slice(b"1\r\ny\r\n0\r\n\r\n");
    assert_eq!(
        response(header, &chunk).await,
        Err(ThumbnailError::TooLarge)
    );
    let large = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
        MAX_THUMBNAIL_BYTES + 1
    );
    assert_eq!(response(&large, b"").await, Err(ThumbnailError::TooLarge));
}

struct Replay(Vec<u8>);

#[async_trait]
impl DanbooruTransport for Replay {
    async fn get_response(&self, url: Url) -> Result<Response, ProviderError> {
        assert_eq!(url.path(), "/posts.json");
        Ok(http::Response::new(self.0.clone()).into())
    }
}

#[tokio::test]
async fn filtered_search_loads_only_visible_eligible_preview_urls() {
    let (listener, base) = listener().await;
    let recorded: Vec<Value> =
        serde_json::from_slice(include_bytes!("fixtures/danbooru/posts.json")).unwrap();
    let mut rows = Vec::new();
    for (i, label) in ["visible", "hidden", "offscreen", "missing"]
        .iter()
        .enumerate()
    {
        let mut row = recorded[0].clone();
        row["id"] = json!(i + 1);
        row["rating"] = json!(if i == 1 { "e" } else { "g" });
        row["preview_file_url"] = if i == 3 {
            Value::Null
        } else {
            json!(format!("{base}/{label}"))
        };
        row["file_url"] = json!(format!("{base}/original"));
        rows.push(row);
    }
    let adapter = DanbooruProvider::with_transport(Replay(serde_json::to_vec(&rows).unwrap()));
    let mut page = search_posts(
        &adapter,
        &SearchQuery::new(vec![]),
        PageRequest {
            number: 1.try_into().unwrap(),
            size: 5.try_into().unwrap(),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        page.posts.iter().map(|p| p.id.number).collect::<Vec<_>>(),
        [1, 3, 4]
    );
    page.posts.remove(1);
    let server = tokio::spawn(async move {
        let mut stream = accept(&listener, "visible").await;
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\nx")
            .await
            .unwrap();
    });
    let cache = Arc::new(Cache::default());
    let mut session =
        ThumbnailSession::new(Arc::new(HttpThumbnailSource::new().unwrap()), cache.clone());
    let mut view = session.subscribe();
    session.set_visible(&page.posts);
    timeout(Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap();
    timeout(
        Duration::from_secs(3),
        view.wait_for(|v| matches!(v[0].state, ThumbnailState::Ready(_))),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(view.borrow()[1].state, ThumbnailState::MissingPreview);
    assert_eq!(
        cache.reads.lock().unwrap().as_slice(),
        [page.posts[0].id.clone()]
    );
    assert_eq!(cache.writes.lock().unwrap().as_slice(), [b"x"]);
}

#[tokio::test]
async fn thumbnail_diagnostics_preserve_retry_after_and_reject_html() {
    let limited = response(
        "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 7\r\nContent-Length: 0\r\n\r\n",
        b"",
    )
    .await
    .unwrap_err()
    .diagnostic();
    assert_eq!(limited.code(), "rate_limited");
    assert_eq!(limited.retry_after, Some(Duration::from_secs(7)));
    let html = response(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 7\r\n\r\n",
        b"private",
    )
    .await
    .unwrap_err();
    assert_eq!(html.diagnostic().code(), "unexpected_html");
    assert!(!format!("{html:?}").contains("private"));
}

#[tokio::test]
async fn tls_failure_does_not_disclose_a_request_url() {
    let (listener, base) = listener().await;
    let url = format!("{}/private?tag=secret", base.replace("http:", "https:"));
    let source = HttpThumbnailSource::new().unwrap();
    let serve = async {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut hello = [0; 4096];
        assert!(socket.read(&mut hello).await.unwrap() > 0);
        socket
            .write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n")
            .await
            .unwrap();
    };
    let (result, ()) = timeout(Duration::from_secs(5), async {
        tokio::join!(source.fetch(&url), serve)
    })
    .await
    .unwrap();
    let error = result.unwrap_err();
    assert_eq!(error.diagnostic().code(), "tls");
    assert!(!format!("{error:?} {error}").contains("secret"));
}
