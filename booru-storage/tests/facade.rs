use std::{
    fs,
    num::NonZeroU32,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use booru_core::{
    AppFacade, AutocompleteState, CancelResult, DownloadError, DownloadJob, DownloadState, JobId,
    Original, OriginalBody, OriginalError, OriginalSource, PageRequest, Post, PostId, PostPage,
    Provider, ProviderError, Rating, SearchQuery, SelectedPost, SiteId, SiteSession, Tag,
    TagSuggestion, ThumbnailError, ThumbnailSource, ThumbnailState,
};
use booru_storage::{
    AppPaths, CachePolicy, CacheStore, DiskDownloadStore, DiskThumbnailCache, FileStore,
    MetadataStore,
};
use rusqlite::Connection;
use tokio::{
    sync::{Semaphore, watch},
    time::timeout,
};

const WAIT: Duration = Duration::from_secs(5);

struct Catalog(Post);
impl Catalog {
    fn new() -> Arc<Self> {
        Arc::new(Self(Post::new(
            PostId {
                site: SiteId::new("one").unwrap(),
                number: 7,
            },
            ["skyline", "night", "skyline"]
                .map(|s| Tag::new(s).unwrap())
                .into(),
            Rating::General,
            Some("preview".into()),
            Some("original".into()),
        )))
    }
}

#[async_trait]
impl Provider for Catalog {
    fn site_id(&self) -> &SiteId {
        &self.0.id.site
    }
    async fn suggest_tags(
        &self,
        prefix: &str,
        _: NonZeroU32,
    ) -> Result<Vec<TagSuggestion>, ProviderError> {
        assert_eq!(prefix, "sky");
        Ok(vec![TagSuggestion {
            category: None,
            name: self.0.tags[0].name.clone(),
            post_count: Some(5),
        }])
    }
    async fn search(
        &self,
        query: &SearchQuery,
        page: PageRequest,
    ) -> Result<PostPage, ProviderError> {
        assert_eq!(query.tags, std::slice::from_ref(&self.0.tags[0].name));
        assert_eq!(page.number.get(), 1);
        Ok(PostPage {
            posts: vec![self.0.clone()],
            ..Default::default()
        })
    }
}

struct Media {
    thumbnails: AtomicUsize,
    originals: AtomicUsize,
    finish: Arc<Semaphore>,
}
impl Media {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            thumbnails: AtomicUsize::new(0),
            originals: AtomicUsize::new(0),
            finish: Arc::new(Semaphore::new(0)),
        })
    }
}

#[async_trait]
impl ThumbnailSource for Media {
    async fn fetch(&self, url: &str) -> Result<Vec<u8>, ThumbnailError> {
        assert_eq!(url, "preview");
        self.thumbnails.fetch_add(1, Ordering::Relaxed);
        Ok(b"thumbnail".into())
    }
}

struct Body {
    chunks: std::array::IntoIter<&'static [u8], 2>,
    finish: Arc<Semaphore>,
}
#[async_trait]
impl OriginalBody for Body {
    fn content_length(&self) -> Option<u64> {
        Some(8)
    }
    async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, OriginalError> {
        if self.chunks.len() == 1 {
            self.finish.acquire().await.unwrap().forget();
        }
        Ok(self.chunks.next().map(<[u8]>::to_vec))
    }
}
#[async_trait]
impl OriginalSource for Media {
    async fn open(&self, url: &str) -> Result<Original, OriginalError> {
        assert_eq!(url, "original");
        self.originals.fetch_add(1, Ordering::Relaxed);
        Ok(Original {
            extension: Some("png".into()),
            body: Box::new(Body {
                chunks: [b"orig".as_slice(), b"inal"].into_iter(),
                finish: self.finish.clone(),
            }),
        })
    }
}

fn paths(root: &Path) -> AppPaths {
    AppPaths::new(root.join("config"), root.join("data"), root.join("cache"))
}

fn app(paths: &AppPaths, media: &Arc<Media>) -> AppFacade {
    let cache = DiskThumbnailCache::new(CacheStore::open(paths, CachePolicy::default()).unwrap());
    let store = DiskDownloadStore::new(FileStore::new(paths), MetadataStore::open(paths).unwrap());
    AppFacade::new(
        media.clone(),
        Arc::new(cache),
        media.clone(),
        Arc::new(store),
    )
}

async fn select(site: &SiteSession, tag: Tag) -> SelectedPost {
    site.search(
        &SearchQuery::new(vec![tag]),
        PageRequest {
            number: NonZeroU32::MIN,
            size: NonZeroU32::MIN,
        },
    )
    .await
    .unwrap()
    .posts
    .pop()
    .unwrap()
}

async fn thumbnail(site: &mut SiteSession, selected: &SelectedPost) {
    let mut view = site.thumbnails();
    site.set_visible(std::slice::from_ref(selected));
    let cards = timeout(
        WAIT,
        view.wait_for(|v| matches!(v.first().map(|c| &c.state), Some(ThumbnailState::Ready(_)))),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(cards[0].post, selected.post().id);
    assert_eq!(
        cards[0].state,
        ThumbnailState::Ready(b"thumbnail".as_slice().into())
    );
    assert!(cards[0].cache_errors.is_empty());
}

async fn job(
    view: &mut watch::Receiver<Vec<DownloadJob>>,
    id: JobId,
    accept: impl Fn(&DownloadJob) -> bool,
) -> DownloadJob {
    let jobs = timeout(
        WAIT,
        view.wait_for(|v| v.iter().any(|j| j.id == id && accept(j))),
    )
    .await
    .unwrap()
    .unwrap();
    jobs.iter().find(|j| j.id == id).unwrap().clone()
}

#[tokio::test]
async fn suggested_tag_leads_to_a_cached_thumbnail_and_a_published_original() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let media = Media::new();
    let catalog = Catalog::new();
    let mut facade = app(&paths, &media);
    let site = facade.open_site(catalog.clone());
    let mut tags = site.suggestions();
    site.set_input("sky", None);
    let state = timeout(
        WAIT,
        tags.wait_for(|s| matches!(s, AutocompleteState::Ready(Ok(v)) if !v.is_empty())),
    )
    .await
    .unwrap()
    .unwrap()
    .clone();
    let AutocompleteState::Ready(Ok(suggestions)) = state else {
        unreachable!()
    };
    let tag = suggestions[0].name.clone();
    let selected = select(site, tag.clone()).await;
    thumbnail(site, &selected).await;
    assert_eq!(media.thumbnails.load(Ordering::Relaxed), 1);

    // Force a name collision so the assertions exercise the actual returned path.
    fs::create_dir_all(paths.downloads_dir()).unwrap();
    let occupied = paths.downloads_dir().join("post-one-7.png");
    fs::write(&occupied, b"existing").unwrap();
    let mut view = facade.downloads();
    let id = facade.enqueue(&selected);
    assert_eq!(id, facade.enqueue(&selected));
    let writing = job(&mut view, id, |j| j.bytes_written == 4).await;
    assert_eq!(writing.total_bytes, Some(8));
    media.finish.add_permits(1);
    let done = job(&mut view, id, |j| {
        matches!(j.state, DownloadState::Succeeded)
    })
    .await;
    let file = done.saved_file.unwrap();
    assert_eq!(file.path, paths.downloads_dir().join("post-one-7 (1).png"));
    assert_eq!(file.bytes_written, 8);
    assert_eq!(fs::read(&file.path).unwrap(), b"original");
    assert_eq!(fs::read(occupied).unwrap(), b"existing");
    assert_eq!(media.originals.load(Ordering::Relaxed), 1);
    drop(facade);

    let stored = MetadataStore::open(&paths)
        .unwrap()
        .get_post(&selected.post().id)
        .unwrap()
        .unwrap();
    assert_eq!(&stored, selected.post());
    let mut reopened = app(&paths, &media);
    let site = reopened.open_site(catalog);
    let selected = select(site, tag).await;
    thumbnail(site, &selected).await;
    assert_eq!(media.thumbnails.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn facade_cancel_and_metadata_retry_keep_the_job_and_saved_file() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let media = Media::new();
    let mut facade = app(&paths, &media);
    let site = facade.open_site(Catalog::new());
    let selected = select(site, Tag::new("skyline").unwrap()).await;
    let mut view = facade.downloads();
    let id = facade.enqueue(&selected);
    job(&mut view, id, |j| j.bytes_written == 4).await;
    assert_eq!(facade.cancel(id), CancelResult::Requested);
    job(&mut view, id, |j| {
        matches!(j.state, DownloadState::Cancelled)
    })
    .await;
    assert_eq!(fs::read_dir(paths.downloads_dir()).unwrap().count(), 0);
    let mut db = MetadataStore::open(&paths).unwrap();
    assert!(db.get_post(&selected.post().id).unwrap().is_none());

    let conn = Connection::open(paths.metadata_file()).unwrap();
    conn.execute_batch("CREATE TRIGGER reject_tag BEFORE INSERT ON post_tags BEGIN SELECT RAISE(ABORT, 'reject tag'); END;").unwrap();
    media.finish.add_permits(1);
    facade.retry(id).unwrap();
    let failed = job(&mut view, id, |j| {
        matches!(j.state, DownloadState::Failed(_))
    })
    .await;
    let saved = failed.saved_file.unwrap();
    assert!(
        matches!(failed.state, DownloadState::Failed(error) if matches!(error.as_ref(), DownloadError::Metadata { file, .. } if file == &saved))
    );
    assert_eq!(fs::read(&saved.path).unwrap(), b"original");
    assert!(db.get_post(&selected.post().id).unwrap().is_none());
    assert_eq!(media.originals.load(Ordering::Relaxed), 2);

    conn.execute_batch("DROP TRIGGER reject_tag").unwrap();
    facade.retry(id).unwrap();
    let done = job(&mut view, id, |j| {
        matches!(j.state, DownloadState::Succeeded)
    })
    .await;
    assert_eq!(done.saved_file, Some(saved));
    assert_eq!(media.originals.load(Ordering::Relaxed), 2);
    assert_eq!(fs::read_dir(paths.downloads_dir()).unwrap().count(), 1);
    assert_eq!(
        db.get_post(&selected.post().id).unwrap().as_ref(),
        Some(selected.post())
    );
}

#[tokio::test]
async fn destination_is_pinned_through_cancel_duplicate_and_retry() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let media = Media::new();
    let catalog = Catalog::new();
    let cache = DiskThumbnailCache::new(CacheStore::open(&paths, CachePolicy::default()).unwrap());
    let store = Arc::new(DiskDownloadStore::from_paths(&paths));
    let mut facade = AppFacade::new(media.clone(), Arc::new(cache), media.clone(), store.clone());
    let post = select(
        facade.open_site(catalog.clone()),
        catalog.0.tags[0].name.clone(),
    )
    .await;
    let mut jobs = facade.downloads();
    let other = root.path().join("выбор");
    facade.set_download_store(Arc::new(store.with_files(FileStore::in_directory(&other))));
    assert!(!paths.metadata_file().exists());
    let id = facade.enqueue(&post);
    facade.set_download_store(store);
    assert_eq!(facade.enqueue(&post), id);
    job(&mut jobs, id, |j| j.bytes_written == 4).await;
    facade.cancel(id);
    job(&mut jobs, id, |j| {
        matches!(j.state, DownloadState::Cancelled)
    })
    .await;
    assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
    media.finish.add_permits(2);
    facade.retry(id).unwrap();
    for dir in [other, paths.downloads_dir()] {
        let next = if dir == paths.downloads_dir() {
            facade.enqueue(&post)
        } else {
            id
        };
        let saved = job(&mut jobs, next, |j| {
            matches!(j.state, DownloadState::Succeeded)
        })
        .await;
        assert_eq!(saved.saved_file.unwrap().path, dir.join("post-one-7.png"));
    }
    assert!(paths.metadata_file().exists());
}

#[tokio::test]
async fn private_previews_neither_populate_nor_consume_disk_cache() {
    let root = tempfile::tempdir().unwrap();
    let media = Media::new();
    let mut app = app(&paths(root.path()), &media);
    let catalog = Catalog::new();
    let site = catalog.site_id().clone();
    for (private, expected) in [(true, 1), (false, 2), (true, 3), (false, 3)] {
        let q = SearchQuery::new(vec![Tag::new("skyline").unwrap()]);
        let id = if private {
            app.create_private_session(site.clone(), q)
        } else {
            app.create_session(site.clone(), q)
        };
        let s = app
            .activate_session(
                id,
                booru_core::AccountScope::Anonymous,
                booru_core::blacklist::ActiveRules::new(site.clone(), true, &[]),
                NonZeroU32::MIN,
                |_| Ok(catalog.clone()),
            )
            .unwrap();
        let result = s.request_filtered().unwrap().await;
        s.finish_filtered(result).unwrap();
        let p = s.feed().visible().next().unwrap();
        let mut rx = s.thumbnails();
        for _ in 0..2 {
            s.set_filtered_visible(std::slice::from_ref(&p)).unwrap();
            drop(
                timeout(
                    WAIT,
                    rx.wait_for(|v| {
                        matches!(v.first().map(|c| &c.state), Some(ThumbnailState::Ready(_)))
                    }),
                )
                .await
                .unwrap()
                .unwrap(),
            );
            assert_eq!(media.thumbnails.load(Ordering::Relaxed), expected);
            s.set_filtered_visible(&[]).unwrap();
            drop(
                timeout(WAIT, rx.wait_for(Vec::is_empty))
                    .await
                    .unwrap()
                    .unwrap(),
            );
        }
        app.close_session(id);
    }
}

#[tokio::test]
async fn history_uses_owner_privacy_and_selected_lifetime() {
    use booru_storage::{History, HistoryPolicy::*};
    let root = tempfile::tempdir().unwrap();
    let p = paths(root.path());
    let mut app = app(&p, &Media::new());
    let site = SiteId::new("one").unwrap();
    let query = |text| SearchQuery::new(vec![Tag::new(text).unwrap()]);
    let private = app.create_private_session(site.clone(), query("PRIVATE_MARKER"));
    let normal = app.create_session(site, query("normal"));
    for (policy, days) in [
        (Never, 0),
        (Session, 0),
        (Days7, 7),
        (Days30, 30),
        (Days90, 90),
        (Forever, 0),
    ] {
        let mut h = History::open(&p, policy, 100).unwrap();
        h.record_search(&app, private, 100).unwrap();
        assert!(h.recent(100).unwrap().is_empty());
        h.record_search(&app, normal, 100).unwrap();
        assert_eq!(h.recent(100).unwrap().len(), usize::from(policy != Never));
        drop(h);
        let mut h = History::open(&p, policy, 101).unwrap();
        if days > 0 {
            assert_eq!(h.recent(99 + days * 86400).unwrap().len(), 1);
            assert!(h.recent(100 + days * 86400).unwrap().is_empty());
        } else {
            assert_eq!(
                h.recent(1_000_000_000).unwrap().len(),
                usize::from(policy == Forever)
            );
        }
    }
}
