use std::{fs, path::Path, time::Duration};

use booru_api::download::HttpOriginalSource;
use booru_core::{
    DownloadError, DownloadStore, OriginalError, Post, PostId, Rating, SiteId, Tag, download_post,
};
use booru_storage::{AppPaths, DiskDownloadStore, FileStore, MetadataStore};
use rusqlite::Connection;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    task::JoinHandle,
    time::{sleep, timeout},
};

fn paths(root: &Path) -> AppPaths {
    AppPaths::new(root.join("config"), root.join("data"), root.join("cache"))
}

fn post(url: String) -> Post {
    Post::new(
        PostId {
            site: SiteId::new("one").unwrap(),
            number: 7,
        },
        ["z", "ёж", "z"].map(|s| Tag::new(s).unwrap()).into(),
        Rating::General,
        Some("https://unused.invalid/preview".into()),
        Some(url),
    )
}

// Serve exactly one anonymous request. Any second request to this address will fail.
async fn server<F, Fut>(target: &'static str, respond: F) -> (String, JoinHandle<()>)
where
    F: FnOnce(TcpStream) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let url = format!("http://{}{target}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        drop(listener);
        let mut reader = BufReader::new(socket);
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        assert_eq!(line, format!("GET {target} HTTP/1.1\r\n"));
        let mut user_agent = false;
        loop {
            line.clear();
            assert_ne!(reader.read_line(&mut line).await.unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            let header = line.to_ascii_lowercase();
            user_agent |= header.starts_with("user-agent: booru-what/");
            assert!(!header.starts_with("authorization:") && !header.starts_with("cookie:"));
        }
        assert!(user_agent);
        respond(reader.into_inner()).await;
    });
    (url, task)
}

async fn fixed(target: &'static str, response: &'static [u8]) -> (String, JoinHandle<()>) {
    server(target, move |mut socket: TcpStream| async move {
        socket.write_all(response).await.unwrap();
    })
    .await
}

// Let the server finish only after a chunk is on disk and the new final name is still absent.
async fn wait_for_staging(directory: &Path, final_path: &Path) {
    timeout(Duration::from_secs(5), async {
        loop {
            assert!(!final_path.exists());
            if let Ok(mut entries) = fs::read_dir(directory)
                && entries.any(|e| {
                    let e = e.unwrap();
                    !e.file_name().to_string_lossy().starts_with("post-")
                        && e.metadata().unwrap().len() > 0
                })
            {
                return;
            }
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn large_original_streams_to_custom_directory_and_metadata_survives_reopen() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let directory = root.path().join("chosen");
    fs::create_dir(&directory).unwrap();
    let occupied = directory.join("post-one-7.jpg");
    fs::write(&occupied, b"keep").unwrap();
    let expected = directory.join("post-one-7 (1).jpg");
    let store = DiskDownloadStore::new(
        FileStore::in_directory(&directory),
        MetadataStore::open(&paths).unwrap(),
    );
    let source = HttpOriginalSource::new().unwrap();
    let stage = directory.clone();
    let target = expected.clone();
    const PREFIX: usize = 8 * 1024 * 1024;
    let (url, served) = server(
        "/file.JPG?download=.png",
        move |mut socket: TcpStream| async move {
            socket
                .write_all(
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", PREFIX + 1).as_bytes(),
                )
                .await
                .unwrap();
            let block = vec![b'x'; 64 * 1024];
            for _ in 0..PREFIX / block.len() {
                socket.write_all(&block).await.unwrap();
            }
            wait_for_staging(&stage, &target).await;
            socket.write_all(b"!").await.unwrap();
        },
    )
    .await;
    let post = post(format!("{url}#fake.gif"));
    let saved = download_post(&post, &source, &store).await.unwrap();
    served.await.unwrap();
    assert_eq!(saved.id, post.id);
    assert_eq!(saved.file.path, expected);
    assert_eq!(saved.file.bytes_written, PREFIX as u64 + 1);
    let bytes = fs::read(expected).unwrap();
    assert_eq!(bytes.len(), PREFIX + 1);
    assert!(bytes[..PREFIX].iter().all(|b| *b == b'x'));
    assert_eq!(bytes[PREFIX], b'!');
    assert_eq!(fs::read(occupied).unwrap(), b"keep");
    assert_eq!(fs::read_dir(directory).unwrap().count(), 2);
    drop(store);
    assert_eq!(
        MetadataStore::open(&paths)
            .unwrap()
            .get_post(&post.id)
            .unwrap(),
        Some(post)
    );
}

#[tokio::test]
async fn bad_http_responses_preserve_prior_metadata_and_clean_staging() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let old = post("before".into());
    let mut metadata = MetadataStore::open(&paths).unwrap();
    metadata.save_post(&old).unwrap();
    let store = DiskDownloadStore::new(FileStore::new(&paths), metadata);
    let source = HttpOriginalSource::new().unwrap();
    for (response, status) in [
        (
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 1\r\n\r\nx".as_slice(),
            Some(404),
        ),
        (
            b"HTTP/1.1 206 Partial Content\r\nContent-Length: 1\r\n\r\nx",
            Some(206),
        ),
        (
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
            None,
        ),
    ] {
        let (url, served) = fixed("/image", response).await;
        let err = download_post(&post(url), &source, &store)
            .await
            .unwrap_err();
        match status {
            Some(code) => assert!(
                matches!(err, DownloadError::Original(OriginalError::HttpStatus(s)) if s == code)
            ),
            None => assert!(matches!(err, DownloadError::Original(OriginalError::Empty))),
        }
        served.await.unwrap();
    }
    let directory = paths.downloads_dir();
    let (url, served) = server("/image", move |mut socket: TcpStream| async move {
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nx")
            .await
            .unwrap();
        wait_for_staging(&directory, &directory.join("post-one-7.bin")).await;
    })
    .await;
    assert!(matches!(
        download_post(&post(url), &source, &store).await,
        Err(DownloadError::Original(OriginalError::Transport(_)))
    ));
    served.await.unwrap();
    assert_eq!(fs::read_dir(paths.downloads_dir()).unwrap().count(), 0);
    assert_eq!(
        MetadataStore::open(&paths)
            .unwrap()
            .get_post(&old.id)
            .unwrap(),
        Some(old)
    );
}

#[tokio::test]
async fn file_error_preserves_prior_metadata() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let old = post("before".into());
    let mut metadata = MetadataStore::open(&paths).unwrap();
    metadata.save_post(&old).unwrap();
    fs::write(paths.downloads_dir(), b"occupied").unwrap();
    let store = DiskDownloadStore::new(FileStore::new(&paths), metadata);
    let (url, served) = fixed("/image", b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\nx").await;
    assert!(matches!(
        download_post(&post(url), &HttpOriginalSource::new().unwrap(), &store).await,
        Err(DownloadError::File(_))
    ));
    served.await.unwrap();
    assert_eq!(fs::read(paths.downloads_dir()).unwrap(), b"occupied");
    assert_eq!(
        MetadataStore::open(&paths)
            .unwrap()
            .get_post(&old.id)
            .unwrap(),
        Some(old)
    );
}

#[tokio::test]
async fn metadata_failure_returns_published_file_and_allows_metadata_only_retry() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let old = post("before".into());
    let mut metadata = MetadataStore::open(&paths).unwrap();
    metadata.save_post(&old).unwrap();
    let conn = Connection::open(paths.metadata_file()).unwrap();
    conn.execute_batch("CREATE TRIGGER reject_tag BEFORE INSERT ON post_tags BEGIN SELECT RAISE(ABORT, 'reject tag'); END;").unwrap();
    let store = DiskDownloadStore::new(FileStore::new(&paths), metadata);
    let (url, served) = fixed(
        "/file.too-long-ext?name=.jpg",
        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok",
    )
    .await;
    let post = post(url);
    let error = download_post(&post, &HttpOriginalSource::new().unwrap(), &store)
        .await
        .unwrap_err();
    served.await.unwrap();
    let DownloadError::Metadata { file, source } = error else {
        panic!("{error}");
    };
    assert!(source.to_string().contains("reject tag"));
    assert_eq!(file.path, paths.downloads_dir().join("post-one-7.bin"));
    assert_eq!(file.bytes_written, 2);
    assert_eq!(fs::read(&file.path).unwrap(), b"ok");
    let mut reader = MetadataStore::open(&paths).unwrap();
    assert_eq!(reader.get_post(&post.id).unwrap(), Some(old));
    conn.execute_batch("DROP TRIGGER reject_tag").unwrap();
    store.save_metadata(&post).await.unwrap();
    assert_eq!(reader.get_post(&post.id).unwrap(), Some(post));
    assert_eq!(fs::read_dir(paths.downloads_dir()).unwrap().count(), 1);
}
