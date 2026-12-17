//! Application entry points for a client with one active site/account and a shared download queue.

use std::{num::NonZeroU32, sync::Arc};

use tokio::sync::watch;

use crate::{
    AutocompleteSession, AutocompleteState, CancelResult, DownloadError, DownloadJob,
    DownloadQueue, DownloadedPost, JobId, OriginalSource, PageRequest, Post, Provider,
    ProviderError, QueueDownloadStore, RetryError, SearchQuery, SkippedPost, ThumbnailCache,
    ThumbnailCard, ThumbnailSession, ThumbnailSource, download_post, search_posts,
};

/// An owned post from a client-filtered search page. The client can inspect it for display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedPost(Post);

impl SelectedPost {
    pub fn post(&self) -> &Post {
        &self.0
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct SearchPage {
    pub posts: Vec<SelectedPost>,
    pub skipped: Vec<SkippedPost>,
    pub has_next: bool,
}

/// Input and viewport state scoped to a single provider instance.
pub struct SiteSession {
    provider: Arc<dyn Provider>,
    autocomplete: AutocompleteSession,
    thumbnails: ThumbnailSession,
}

impl SiteSession {
    pub fn set_input(&mut self, prefix: &str, limit: Option<NonZeroU32>) {
        self.autocomplete.set_input(prefix, limit);
    }

    pub fn suggestions(&self) -> watch::Receiver<AutocompleteState> {
        self.autocomplete.subscribe()
    }

    /// Fetch exactly one source page, preserving its diagnostics and continuation.
    pub fn search(
        &self,
        query: &SearchQuery,
        page: PageRequest,
    ) -> impl Future<Output = Result<SearchPage, ProviderError>> + Send + use<> {
        // An in-flight page must not borrow the UI's input or viewport session.
        let provider = self.provider.clone();
        let query = query.clone();
        async move {
            let page = search_posts(provider.as_ref(), &query, page).await?;
            Ok(SearchPage {
                posts: page.posts.into_iter().map(SelectedPost).collect(),
                skipped: page.skipped,
                has_next: page.has_next,
            })
        }
    }

    /// Submit visible results from this session in display order.
    pub fn set_visible(&mut self, posts: &[SelectedPost]) {
        self.thumbnails
            .set_visible_posts(posts.iter().map(SelectedPost::post));
    }

    pub fn thumbnails(&self) -> watch::Receiver<Vec<ThumbnailCard>> {
        self.thumbnails.subscribe()
    }
}

/// Owns the current site session and a queue which survives site and account changes.
/// Create in-memory or disk-backed adapters before construction. Submit work on a Tokio runtime.
pub struct AppFacade {
    thumbnail_source: Arc<dyn ThumbnailSource>,
    cache: Arc<dyn ThumbnailCache>,
    original_source: Arc<dyn OriginalSource>,
    store: Arc<dyn QueueDownloadStore>,
    queue: DownloadQueue,
    site: Option<SiteSession>,
}

impl AppFacade {
    pub fn new(
        thumbnail_source: Arc<dyn ThumbnailSource>,
        cache: Arc<dyn ThumbnailCache>,
        original_source: Arc<dyn OriginalSource>,
        store: Arc<dyn QueueDownloadStore>,
    ) -> Self {
        let queue = DownloadQueue::new(original_source.clone(), store.clone());
        Self {
            thumbnail_source,
            cache,
            original_source,
            store,
            queue,
            site: None,
        }
    }

    /// Replace the current input and viewport, including when switching accounts on one site.
    pub fn open_site(&mut self, provider: Arc<dyn Provider>) -> &mut SiteSession {
        self.site.insert(SiteSession {
            autocomplete: AutocompleteSession::new(provider.clone()),
            provider,
            thumbnails: ThumbnailSession::new(self.thumbnail_source.clone(), self.cache.clone()),
        })
    }

    pub fn site(&mut self) -> Option<&mut SiteSession> {
        self.site.as_mut()
    }

    pub fn close_site(&mut self) {
        self.site = None;
    }

    /// Optional larger display image. Never substitute the download or pollute the thumbnail cache.
    pub fn sample(
        &self,
        selected: &SelectedPost,
    ) -> Option<impl Future<Output = Result<Vec<u8>, crate::ThumbnailError>> + Send + use<>> {
        let url = selected.post().sample_url()?.to_owned();
        let source = self.thumbnail_source.clone();
        Some(async move { source.fetch(&url).await })
    }

    /// A started download owns its selection and can outlive the site session.
    pub fn download(
        &self,
        post: &SelectedPost,
    ) -> impl Future<Output = Result<DownloadedPost, DownloadError>> + Send + use<> {
        let post = post.clone();
        let source = self.original_source.clone();
        let store = self.store.clone();
        async move { download_post(post.post(), source.as_ref(), store.as_ref()).await }
    }

    /// Only future submissions use this destination. Existing jobs retain theirs on retry.
    pub fn set_download_store(&mut self, store: Arc<dyn QueueDownloadStore>) {
        self.store = store;
    }

    pub fn enqueue(&self, post: &SelectedPost) -> JobId {
        self.queue
            .enqueue_to(post.post().clone(), self.store.clone())
    }

    /// The latest snapshot of all jobs. Release borrowed snapshots before commands or awaits.
    pub fn downloads(&self) -> watch::Receiver<Vec<DownloadJob>> {
        self.queue.subscribe()
    }

    pub fn cancel(&self, job: JobId) -> CancelResult {
        self.queue.cancel(job)
    }

    pub fn retry(&self, job: JobId) -> Result<(), RetryError> {
        self.queue.retry(job)
    }
}
