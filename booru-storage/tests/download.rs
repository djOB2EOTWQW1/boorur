use std::{fs, path::Path, sync::Arc, time::Duration};

use booru_api::download::HttpOriginalSource;
use booru_core::{
    CancelResult, DownloadError, DownloadJob, DownloadQueue, DownloadState, DownloadStore, JobId,
    OriginalError, Post, PostId, Rating, SiteId, Tag, download_post,
};
use booru_storage::{AppPaths, DiskDownloadStore, FileStore, MetadataStore};
use rusqlite::Connection;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::{oneshot, watch},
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
            user_agent |= header.starts_with("user-agent: boorur/");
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

// These scenarios each have one in-flight download, possibly beside an older post.
fn staged_file(directory: &Path) -> Option<std::path::PathBuf> {
    let path = fs::read_dir(directory)
        .ok()?
        .map(Result::unwrap)
        .find(|e| !e.file_name().to_string_lossy().starts_with("post-"))?
        .path();
    #[cfg(unix)]
    let path = fs::read_dir(path).unwrap().next()?.unwrap().path();
    Some(path)
}

// Let the server finish only after a chunk is on disk and the new final name is still absent.
async fn wait_for_staging(directory: &Path, final_path: &Path) {
    timeout(Duration::from_secs(5), async {
        loop {
            assert!(!final_path.exists());
            if let Some(path) = staged_file(directory)
                && fs::metadata(path).unwrap().len() > 0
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
    let media = MetadataStore::open(&paths)
        .unwrap()
        .local_media_page("ёж", None, 10, |_| Default::default())
        .unwrap();
    assert_eq!(media.len(), 1);
    assert_eq!(media[0].post.id, post.id);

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
    assert_eq!(error.diagnostic().code(), "sqlite");
    assert!(!format!("{:?}", error.diagnostic()).contains("reject tag"));
    let DownloadError::Metadata { file, source } = error else {
        panic!("{error}");
    };
    assert!(!source.to_string().contains("reject tag"));
    assert!(source.source().unwrap().to_string().contains("reject tag"));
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

fn queue(paths: &AppPaths) -> DownloadQueue {
    DownloadQueue::new(
        Arc::new(HttpOriginalSource::new().unwrap()),
        Arc::new(DiskDownloadStore::new(
            FileStore::new(paths),
            MetadataStore::open(paths).unwrap(),
        )),
    )
}

async fn wait_job(
    view: &mut watch::Receiver<Vec<DownloadJob>>,
    id: JobId,
    predicate: impl Fn(&DownloadJob) -> bool,
) -> DownloadJob {
    let snapshot = timeout(
        Duration::from_secs(5),
        view.wait_for(|jobs| jobs.iter().any(|j| j.id == id && predicate(j))),
    )
    .await
    .unwrap()
    .unwrap();
    snapshot.iter().find(|j| j.id == id).unwrap().clone()
}

#[tokio::test]
async fn queue_reports_disk_progress_with_known_and_unknown_lengths() {
    for chunked in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let paths = paths(root.path());
        let queue = queue(&paths);
        let mut view = queue.subscribe();
        let (finish, wait) = oneshot::channel();
        let (url, served) = server("/file.jpg", move |mut socket| async move {
            let prefix: &[u8] = if chunked {
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\none\r\n"
            } else {
                b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\none"
            };
            socket.write_all(prefix).await.unwrap();
            wait.await.unwrap();
            socket
                .write_all(if chunked {
                    b"3\r\ntwo\r\n0\r\n\r\n"
                } else {
                    b"two"
                })
                .await
                .unwrap();
        })
        .await;
        let post = post(url);
        let id = queue.enqueue(post.clone());
        assert_eq!(queue.enqueue(post.clone()), id);
        let partial = wait_job(&mut view, id, |j| j.bytes_written == 3).await;
        assert_eq!(partial.total_bytes, (!chunked).then_some(6));
        let staged = staged_file(&paths.downloads_dir()).unwrap();
        assert_eq!(fs::read(staged).unwrap(), b"one");
        assert!(!paths.downloads_dir().join("post-one-7.jpg").exists());
        finish.send(()).unwrap();
        let done = wait_job(&mut view, id, |j| {
            matches!(j.state, DownloadState::Succeeded)
        })
        .await;
        let file = done.saved_file.unwrap();
        assert_eq!(done.bytes_written, file.bytes_written);
        assert_eq!(done.bytes_written, fs::metadata(&file.path).unwrap().len());
        assert_eq!(fs::read(file.path).unwrap(), b"onetwo");
        assert_eq!(
            MetadataStore::open(&paths)
                .unwrap()
                .get_post(&post.id)
                .unwrap(),
            Some(post)
        );
        served.await.unwrap();
    }
}

#[tokio::test]
async fn cancelling_http_open_or_body_closes_connection_and_cleans_disk() {
    use tokio::io::AsyncReadExt;
    for send_body in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let paths = paths(root.path());
        let queue = queue(&paths);
        let mut view = queue.subscribe();
        let (ready, wait) = oneshot::channel();
        let (url, served) = server("/image", move |mut socket| async move {
            if send_body {
                socket
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\nabc")
                    .await
                    .unwrap();
            }
            ready.send(()).unwrap();
            assert_eq!(socket.read(&mut [0]).await.unwrap(), 0);
        })
        .await;
        let post = post(url);
        let id = queue.enqueue(post.clone());
        wait.await.unwrap();
        if send_body {
            wait_job(&mut view, id, |j| j.bytes_written == 3).await;
        }
        assert_eq!(queue.cancel(id), CancelResult::Requested);
        wait_job(&mut view, id, |j| {
            matches!(j.state, DownloadState::Cancelled)
        })
        .await;
        assert!(
            !paths.downloads_dir().exists()
                || fs::read_dir(paths.downloads_dir()).unwrap().count() == 0
        );
        assert!(
            MetadataStore::open(&paths)
                .unwrap()
                .get_post(&post.id)
                .unwrap()
                .is_none()
        );
        timeout(Duration::from_secs(2), served)
            .await
            .unwrap()
            .unwrap();
    }
}

#[tokio::test]
async fn queue_retries_only_metadata_and_preserves_published_path() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let queue = queue(&paths);
    let mut view = queue.subscribe();
    let conn = Connection::open(paths.metadata_file()).unwrap();
    conn.execute_batch("CREATE TRIGGER reject_tag BEFORE INSERT ON post_tags BEGIN SELECT RAISE(ABORT, 'reject tag'); END;").unwrap();
    let (url, served) = fixed("/image", b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").await;
    let post = post(url);
    let id = queue.enqueue(post.clone());
    let failed = wait_job(&mut view, id, |j| matches!(&j.state, DownloadState::Failed(e) if matches!(e.as_ref(), DownloadError::Metadata { .. }))).await;
    served.await.unwrap(); // The listener has closed permanently.
    let saved = failed.saved_file.unwrap();
    assert_eq!(fs::read(&saved.path).unwrap(), b"ok");
    let mut reader = MetadataStore::open(&paths).unwrap();
    assert!(reader.get_post(&post.id).unwrap().is_none());
    queue.retry(id).unwrap();
    wait_job(&mut view, id, |j| {
        matches!(j.state, DownloadState::Failed(_))
    })
    .await;
    conn.execute_batch("DROP TRIGGER reject_tag").unwrap();
    queue.retry(id).unwrap();
    let done = wait_job(&mut view, id, |j| {
        matches!(j.state, DownloadState::Succeeded)
    })
    .await;
    assert_eq!(done.saved_file.unwrap(), saved);
    assert_eq!(done.bytes_written, 2);
    let entries = reader
        .local_media_page("", None, 10, |_| Default::default())
        .unwrap();
    assert_eq!(entries.len(), 1);
    assert!(entries[0].file.open_matching().is_ok());
    assert_eq!(reader.get_post(&post.id).unwrap(), Some(post));
    assert_eq!(fs::read_dir(paths.downloads_dir()).unwrap().count(), 1);
}

#[tokio::test]
async fn queue_honors_http_retry_after_and_restarts_truncated_files_at_zero() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let queue = queue(&paths);
    let mut view = queue.subscribe();
    let (url, served) = fixed(
        "/busy",
        b"HTTP/1.1 503 Busy\r\nRetry-After: 30\r\nContent-Length: 0\r\n\r\n",
    )
    .await;
    let id = queue.enqueue(post(url));
    wait_job(&mut view, id, |j| matches!(j.state, DownloadState::WaitingRetry { delay } if delay == Duration::from_secs(30))).await;
    assert_eq!(queue.cancel(id), CancelResult::Requested);
    served.await.unwrap();

    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let url = format!("http://{}/image", listener.local_addr().unwrap());
    let (cut, wait_cut) = oneshot::channel();
    let (finish, wait_finish) = oneshot::channel();
    let served = tokio::spawn(async move {
        async fn get(listener: &TcpListener) -> TcpStream {
            let (socket, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(socket);
            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            assert_eq!(line, "GET /image HTTP/1.1\r\n");
            while line != "\r\n" {
                line.clear();
                assert_ne!(reader.read_line(&mut line).await.unwrap(), 0);
            }
            reader.into_inner()
        }
        let mut first = get(&listener).await;
        first
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\npartial")
            .await
            .unwrap();
        wait_cut.await.unwrap();
        drop(first);
        let mut second = get(&listener).await;
        wait_finish.await.unwrap();
        second
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
            .await
            .unwrap();
    });
    let job = queue.enqueue(post(url));
    wait_job(&mut view, job, |j| j.bytes_written == 7).await;
    cut.send(()).unwrap();
    wait_job(&mut view, job, |j| {
        matches!(j.state, DownloadState::WaitingRetry { .. })
    })
    .await;
    assert_eq!(fs::read_dir(paths.downloads_dir()).unwrap().count(), 0);
    wait_job(&mut view, job, |j| {
        j.attempt == 2 && j.bytes_written == 0 && j.total_bytes.is_none()
    })
    .await;
    finish.send(()).unwrap();
    let done = wait_job(&mut view, job, |j| {
        matches!(j.state, DownloadState::Succeeded)
    })
    .await;
    assert_eq!(fs::read(done.saved_file.unwrap().path).unwrap(), b"ok");
    assert_eq!(fs::read_dir(paths.downloads_dir()).unwrap().count(), 1);
    served.await.unwrap();
}

// Occupy the only blocking worker just before the second write or the final publication.
// The queue must keep the slot until the submitted operation can observe cancellation.
#[test]
fn cancellation_drains_blocked_disk_work_and_can_win_at_eof() {
    use async_trait::async_trait;
    use booru_core::{Original, OriginalBody, OriginalSource};
    use std::{
        num::NonZeroUsize,
        sync::{Mutex, mpsc},
    };

    struct Body {
        first: bool,
        at_eof: bool,
        blocked: Option<(oneshot::Sender<()>, mpsc::Receiver<()>)>,
    }
    #[async_trait]
    impl OriginalBody for Body {
        async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, OriginalError> {
            if self.first {
                self.first = false;
                return Ok(Some(vec![1]));
            }
            if let Some((started, release)) = self.blocked.take() {
                tokio::task::spawn_blocking(move || {
                    started.send(()).unwrap();
                    let _ = release.recv();
                });
                if !self.at_eof {
                    return Ok(Some(vec![2]));
                }
            }
            Ok(None)
        }
    }

    struct Source(Mutex<Option<Body>>);
    #[async_trait]
    impl OriginalSource for Source {
        async fn open(&self, _: &str) -> Result<Original, OriginalError> {
            Ok(Original {
                extension: None,
                body: Box::new(self.0.lock().unwrap().take().unwrap()),
            })
        }
    }

    let runtime = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(1)
        .enable_time()
        .build()
        .unwrap();
    runtime.block_on(async {
        for at_eof in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let paths = paths(root.path());
            let (started, wait) = oneshot::channel();
            let (release, blocked) = mpsc::channel();
            let source = Source(Mutex::new(Some(Body {
                first: true,
                at_eof,
                blocked: Some((started, blocked)),
            })));
            let store = DiskDownloadStore::new(
                FileStore::new(&paths),
                MetadataStore::open(&paths).unwrap(),
            );
            let queue =
                DownloadQueue::with_limit(Arc::new(source), Arc::new(store), NonZeroUsize::MIN);
            let mut view = queue.subscribe();
            let post = post("original".into());
            let id = queue.enqueue(post.clone());
            let missing = Post::new(
                PostId {
                    site: post.id.site.clone(),
                    number: 8,
                },
                vec![],
                Rating::General,
                None,
                None,
            );
            let next = queue.enqueue(missing);
            timeout(Duration::from_secs(5), wait)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(queue.cancel(id), CancelResult::Requested);
            assert!(
                view.borrow()
                    .iter()
                    .any(|j| j.id == id && matches!(j.state, DownloadState::Cancelling))
            );
            assert!(
                view.borrow()
                    .iter()
                    .any(|j| j.id == next && matches!(j.state, DownloadState::Queued))
            );
            release.send(()).unwrap();
            wait_job(&mut view, id, |j| {
                matches!(j.state, DownloadState::Cancelled)
            })
            .await;
            wait_job(&mut view, next, |j| {
                matches!(j.state, DownloadState::Failed(_))
            })
            .await;
            assert_eq!(fs::read_dir(paths.downloads_dir()).unwrap().count(), 0);
            assert!(
                MetadataStore::open(&paths)
                    .unwrap()
                    .get_post(&post.id)
                    .unwrap()
                    .is_none()
            );
        }
    });
}

#[tokio::test]
async fn planned_download_publishes_actual_sample_and_retries_only_metadata() {
    use booru_core::{
        DownloadDate, DownloadOptions, DownloadQuality, DownloadRoot, DownloadTemplate,
    };
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let queue = queue(&paths);
    let mut view = queue.subscribe();
    let conn = Connection::open(paths.metadata_file()).unwrap();
    conn.execute_batch("CREATE TRIGGER reject_tag BEFORE INSERT ON post_tags BEGIN SELECT RAISE(ABORT, 'reject tag'); END;").unwrap();
    let options = DownloadOptions {
        root: DownloadRoot::pictures(root.path().to_owned()).unwrap(),
        quality: DownloadQuality::Sample,
        template: DownloadTemplate::new(&["{site}", "{date}", "{query}"], "{id}").unwrap(),
    };
    let folder = root.path().join("boorur/one/14.02.2054");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("7.webp"), b"keep").unwrap();
    let (sample, served) = fixed(
        "/sample.WEBP?ignored=.png",
        b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\nsample",
    )
    .await;
    let original = post("original-not-requested.png".into());
    let id = queue
        .enqueue_planned(
            original.clone().with_sample(Some(sample)),
            options,
            None,
            Arc::new(|| DownloadDate::new(2054, 2, 14)),
        )
        .unwrap();
    let failed = wait_job(&mut view, id, |j| {
        matches!(j.state, DownloadState::Failed(_))
    })
    .await;
    assert!(
        matches!(failed.state, DownloadState::Failed(error) if matches!(error.as_ref(), DownloadError::Metadata { .. }))
    );
    served.await.unwrap();
    let saved = failed.saved_file.unwrap();
    assert_eq!(
        saved.path,
        folder.join("7 (1).webp").canonicalize().unwrap()
    );
    assert_eq!(fs::read(&saved.path).unwrap(), b"sample");
    assert_eq!(fs::read(folder.join("7.webp")).unwrap(), b"keep");
    conn.execute_batch("DROP TRIGGER reject_tag").unwrap();
    queue.retry(id).unwrap();
    let done = wait_job(&mut view, id, |j| {
        matches!(j.state, DownloadState::Succeeded)
    })
    .await;
    assert_eq!(done.saved_file, Some(saved));
    assert_eq!(done.quality, DownloadQuality::Sample);
    assert_eq!(done.bytes_written, 6);
    assert_eq!(fs::read_dir(folder).unwrap().count(), 2);
    assert_eq!(
        MetadataStore::open(&paths)
            .unwrap()
            .get_post(&original.id)
            .unwrap(),
        Some(original)
    );
}

#[cfg(unix)]
#[tokio::test]
async fn planned_destination_rejects_symlink_before_opening_media() {
    use booru_core::{
        DownloadClock, DownloadOptions, DownloadQuality, DownloadRoot, DownloadTemplate,
    };
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let queue = queue(&paths);
    std::os::unix::fs::symlink(outside.path(), root.path().join("boorur")).unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let url = format!("http://{}/file.png", listener.local_addr().unwrap());
    let clock: DownloadClock = Arc::new(|| panic!("date is absent from the template"));
    let id = queue
        .enqueue_planned(
            post(url),
            DownloadOptions {
                root: DownloadRoot::pictures(root.path().to_owned()).unwrap(),
                quality: DownloadQuality::Original,
                template: DownloadTemplate::by_site(),
            },
            None,
            clock,
        )
        .unwrap();
    let failed = wait_job(&mut queue.subscribe(), id, |j| {
        matches!(j.state, DownloadState::Failed(_))
    })
    .await;
    assert!(
        matches!(failed.state, DownloadState::Failed(error) if matches!(error.as_ref(), DownloadError::File(_)))
    );
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
    assert!(
        timeout(Duration::from_millis(30), listener.accept())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn planned_sample_without_a_link_saves_original_and_sample_403_stops() {
    use booru_core::{DownloadOptions, DownloadQuality, DownloadRoot, DownloadTemplate};
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let queue = queue(&paths);
    let mut view = queue.subscribe();
    let options = DownloadOptions {
        root: DownloadRoot::manual(root.path().to_owned()).unwrap(),
        quality: DownloadQuality::Sample,
        template: DownloadTemplate::flat(),
    };
    let (url, served) = fixed(
        "/original.png",
        b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\noriginal",
    )
    .await;
    let id = queue
        .enqueue_planned(
            post(url),
            options.clone(),
            None,
            Arc::new(|| unreachable!()),
        )
        .unwrap();
    let done = wait_job(&mut view, id, |j| {
        matches!(j.state, DownloadState::Succeeded)
    })
    .await;
    served.await.unwrap();
    let file = done.saved_file.unwrap();
    assert_eq!(done.quality, DownloadQuality::Original);
    assert_eq!(file.path, root.path().join("7.png").canonicalize().unwrap());
    assert_eq!(fs::read(file.path).unwrap(), b"original");

    let (sample, served) = fixed(
        "/sample.webp",
        b"HTTP/1.1 403 Forbidden\r\nRetry-After: 30\r\nContent-Length: 0\r\n\r\n",
    )
    .await;
    let id = queue
        .enqueue_planned(
            post("original-must-not-be-opened".into()).with_sample(Some(sample)),
            options,
            None,
            Arc::new(|| unreachable!()),
        )
        .unwrap();
    let failed = wait_job(&mut view, id, |j| {
        matches!(j.state, DownloadState::Failed(_))
    })
    .await;
    served.await.unwrap();
    assert_eq!(failed.attempt, 1);
    assert_eq!(failed.quality, DownloadQuality::Sample);
    assert!(
        matches!(failed.state, DownloadState::Failed(error) if matches!(error.as_ref(), DownloadError::Original(OriginalError::RetryAfter { status: 403, .. })))
    );
    assert!(failed.saved_file.is_none());
}

#[tokio::test]
async fn absent_system_directory_returns_a_request_to_choose_a_directory() {
    use booru_core::{
        DownloadOptions, DownloadPlanError, DownloadQuality, DownloadRoot, DownloadTemplate,
    };
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let queue = queue(&paths);
    let mut view = queue.subscribe();
    let missing = root.path().join("missing-pictures");
    let id = queue
        .enqueue_planned(
            post("media-must-not-be-opened".into()),
            DownloadOptions {
                root: DownloadRoot::pictures(missing.clone()).unwrap(),
                quality: DownloadQuality::Original,
                template: DownloadTemplate::by_site(),
            },
            None,
            Arc::new(|| unreachable!()),
        )
        .unwrap();
    let failed = wait_job(&mut view, id, |j| {
        matches!(j.state, DownloadState::Failed(_))
    })
    .await;
    assert!(
        matches!(failed.state, DownloadState::Failed(error) if matches!(error.as_ref(), DownloadError::Plan(DownloadPlanError::DirectoryRequired)))
    );
    assert!(!missing.exists());
}

#[cfg(unix)]
#[tokio::test]
async fn retry_does_not_follow_a_replaced_download_root() {
    use booru_core::{
        DownloadOptions, DownloadQuality, DownloadRoot, DownloadTemplate, Original, OriginalBody,
        OriginalSource,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Media(AtomicUsize);
    struct Body(Option<Vec<u8>>);

    #[async_trait::async_trait]
    impl OriginalSource for Media {
        async fn open(&self, _: &str) -> Result<Original, OriginalError> {
            if self.0.fetch_add(1, Ordering::Relaxed) == 0 {
                Err(OriginalError::HttpStatus(503))
            } else {
                Ok(Original {
                    extension: Some("png".into()),
                    body: Box::new(Body(Some(b"file".to_vec()))),
                })
            }
        }
    }

    #[async_trait::async_trait]
    impl OriginalBody for Body {
        async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, OriginalError> {
            Ok(self.0.take())
        }
    }

    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let chosen = root.path().join("chosen");
    let other = root.path().join("other");
    fs::create_dir(&chosen).unwrap();
    fs::create_dir(&other).unwrap();
    let media = Arc::new(Media(AtomicUsize::new(0)));
    let queue = DownloadQueue::new(
        media.clone(),
        Arc::new(DiskDownloadStore::from_paths(&paths)),
    );
    let mut view = queue.subscribe();
    let id = queue
        .enqueue_planned(
            post("local-media".into()),
            DownloadOptions {
                root: DownloadRoot::manual(chosen.clone()).unwrap(),
                quality: DownloadQuality::Original,
                template: DownloadTemplate::flat(),
            },
            None,
            Arc::new(|| unreachable!()),
        )
        .unwrap();
    wait_job(&mut view, id, |j| {
        matches!(j.state, DownloadState::WaitingRetry { .. })
    })
    .await;
    fs::rename(&chosen, root.path().join("old")).unwrap();
    std::os::unix::fs::symlink(&other, &chosen).unwrap();
    let done = wait_job(&mut view, id, |j| !j.state.active()).await;
    assert!(
        matches!(done.state, DownloadState::Failed(error) if matches!(error.as_ref(), DownloadError::File(_)))
    );
    assert_eq!(media.0.load(Ordering::Relaxed), 1);
    assert_eq!(fs::read_dir(other).unwrap().count(), 0);
}
