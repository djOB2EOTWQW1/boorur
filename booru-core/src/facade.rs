//! Application entry points for a client with one active site/account and a shared download queue.

use crate::{
    PostPage,
    blacklist::ActiveRules,
    visibility::{Feed, VisiblePost},
};
use std::{
    num::NonZeroU32,
    sync::{Arc, Weak},
};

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
    filtered: Option<FilteredSearch>,
}

struct FilteredSearch {
    query: SearchQuery,
    feed: Feed,
    page: Option<PageRequest>,
    pending: Weak<()>,
    viewport: Vec<VisiblePost>,
}

/// One provider result awaiting application to the search that requested it.
pub struct FilteredPage {
    request: Arc<()>,
    result: Result<PostPage, ProviderError>,
}

#[derive(Debug)]
pub struct FilteredPageSummary {
    pub newly_visible: usize,
    pub has_next: bool,
    pub skipped: Vec<SkippedPost>,
}

#[derive(Debug, thiserror::Error)]
pub enum FilteredSearchError {
    #[error("rule set belongs to a different site")]
    WrongSite,
    #[error("page belongs to an obsolete search")]
    StalePage,
    #[error(transparent)]
    Provider(#[from] ProviderError),
}

#[derive(Debug, thiserror::Error)]
#[error("post selection is no longer visible")]
pub struct HiddenSelection;

/// Empty if a filter change revoked the selection during loading.
pub type FilteredSample = Option<Result<Vec<u8>, crate::ThumbnailError>>;

impl SiteSession {
    /// Begin an opt-in filtered search. Pass resolved site ratings in the query.
    /// The caller can retain temporary show across searches when configured.
    pub fn start_filtered(
        &mut self,
        query: SearchQuery,
        rules: ActiveRules,
        size: NonZeroU32,
        reset_temporary: bool,
    ) -> Result<(), FilteredSearchError> {
        if self.provider.site_id() != rules.site() {
            return Err(FilteredSearchError::WrongSite);
        }
        let temporary = !reset_temporary && self.filtered().is_some_and(Feed::temporary);
        let mut feed = Feed::new(rules, query.ratings.clone());
        feed.reveal(temporary);
        self.filtered = Some(FilteredSearch {
            query,
            feed,
            page: Some(PageRequest {
                number: NonZeroU32::MIN,
                size,
            }),
            pending: Weak::new(),
            viewport: Vec::new(),
        });
        self.thumbnails.set_visible(&[]);
        Ok(())
    }

    pub fn filtered(&self) -> Option<&Feed> {
        self.filtered.as_ref().map(|state| &state.feed)
    }

    /// Fetch one page on demand. A dropped or failed request leaves the cursor retryable.
    pub fn request_filtered(
        &mut self,
    ) -> Option<impl Future<Output = FilteredPage> + Send + use<>> {
        let state = self.filtered.as_mut()?;
        let page = state.page?;
        if state.pending.upgrade().is_some() {
            return None;
        }
        let request = Arc::new(());
        state.pending = Arc::downgrade(&request);
        let provider = Arc::clone(&self.provider);
        let query = state.query.clone();
        Some(async move {
            let result = search_posts(provider.as_ref(), &query, page).await;
            FilteredPage { request, result }
        })
    }

    pub fn finish_filtered(
        &mut self,
        response: FilteredPage,
    ) -> Result<FilteredPageSummary, FilteredSearchError> {
        let state = self
            .filtered
            .as_mut()
            .ok_or(FilteredSearchError::StalePage)?;
        if !state.pending.ptr_eq(&Arc::downgrade(&response.request)) {
            return Err(FilteredSearchError::StalePage);
        }
        state.pending = Weak::new();
        let mut page = state.page.ok_or(FilteredSearchError::StalePage)?;
        let result = response.result?;
        state.page = if result.has_next {
            page.number.checked_add(1).map(|number| {
                page.number = number;
                page
            })
        } else {
            None
        };
        let skipped = result.skipped.clone();
        let newly_visible = state.feed.append(result);
        Ok(FilteredPageSummary {
            skipped,
            newly_visible,
            has_next: state.page.is_some(),
        })
    }

    pub fn reveal_filtered(&mut self, temporary: bool) {
        if let Some(state) = &mut self.filtered {
            state.feed.reveal(temporary);
            self.refresh_filtered_viewport();
        }
    }

    pub fn replace_filtered_rules(&mut self, rules: ActiveRules) -> bool {
        let updated = self
            .filtered
            .as_mut()
            .is_some_and(|state| state.feed.replace_rules(rules));
        if updated {
            self.refresh_filtered_viewport()
        }
        updated
    }

    pub fn set_filtered_visible(&mut self, posts: &[VisiblePost]) -> Result<(), HiddenSelection> {
        let state = self.filtered.as_mut().ok_or(HiddenSelection)?;
        if posts
            .iter()
            .any(|selection| state.feed.resolve(selection).is_none())
        {
            return Err(HiddenSelection);
        }
        state.viewport = posts.to_vec();
        self.refresh_filtered_viewport();
        Ok(())
    }

    fn refresh_filtered_viewport(&mut self) {
        if let Some(state) = &mut self.filtered {
            state.viewport.retain(|p| state.feed.resolve(p).is_some());
            self.thumbnails
                .set_visible_posts(state.viewport.iter().map(VisiblePost::post));
        }
    }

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

    /// Submit a legacy viewport before starting filtered search.
    /// A filtered session uses only set_filtered_visible and filtered media methods.
    pub fn set_visible(&mut self, posts: &[SelectedPost]) {
        if self.filtered.is_none() {
            self.thumbnails
                .set_visible_posts(posts.iter().map(SelectedPost::post));
        }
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
            filtered: None,
            thumbnails: ThumbnailSession::new(self.thumbnail_source.clone(), self.cache.clone()),
        })
    }

    pub fn site(&mut self) -> Option<&mut SiteSession> {
        self.site.as_mut()
    }

    pub fn close_site(&mut self) {
        self.site = None;
    }

    fn resolve_filtered(&self, selection: &VisiblePost) -> Result<SelectedPost, HiddenSelection> {
        self.site
            .as_ref()
            .and_then(SiteSession::filtered)
            .and_then(|feed| feed.resolve(selection))
            .cloned()
            .map(SelectedPost)
            .ok_or(HiddenSelection)
    }

    /// The inner Option is empty when a filter change cancels the sample.
    pub fn filtered_sample(
        &self,
        selection: &VisiblePost,
    ) -> Result<Option<impl Future<Output = FilteredSample> + Send + use<>>, HiddenSelection> {
        let selected = self.resolve_filtered(selection)?;
        let mut revoked = selection.revoked();
        Ok(self.sample(&selected).map(|sample| async move {
            tokio::select! {
                biased;
                _=revoked.changed()=>None,
                result=sample=>Some(result),
            }
        }))
    }

    /// Accepted downloads can finish after the selection is revoked.
    pub fn filtered_download(
        &self,
        selection: &VisiblePost,
    ) -> Result<
        impl Future<Output = Result<DownloadedPost, DownloadError>> + Send + use<>,
        HiddenSelection,
    > {
        let selected = self.resolve_filtered(selection)?;
        Ok(self.download(&selected))
    }

    pub fn filtered_enqueue(&self, selection: &VisiblePost) -> Result<JobId, HiddenSelection> {
        let selected = self.resolve_filtered(selection)?;
        Ok(self.enqueue(&selected))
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
