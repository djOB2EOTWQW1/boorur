//! Application entry points for isolated site sessions and a shared download queue.
type BookmarkPreview = Result<Option<Arc<[u8]>>, crate::ThumbnailCacheError>;
use crate::{FeedImage, Privacy, TabPhase, tab_state::Suspended};

use crate::{
    AccountScope, PostPage, RatingSelection, SessionDraft, SessionError, SessionId, SiteId,
    TabSession,
    blacklist::ActiveRules,
    sessions::{Cooldown, Tab},
    thumbnails::DEFAULT_CONCURRENCY,
    visibility::{Feed, VisiblePost},
};
use std::{
    collections::HashMap,
    num::NonZeroU32,
    sync::{Arc, Weak},
};

use tokio::sync::{Semaphore, watch};

use crate::{
    AutocompleteSession, AutocompleteState, BatchEnqueue, CancelResult, DownloadClock,
    DownloadDate, DownloadError, DownloadJob, DownloadOptions, DownloadPlanError, DownloadPreview,
    DownloadQueue, DownloadedPost, JobId, OriginalSource, PageRequest, Post, Provider,
    ProviderError, QueueDownloadStore, RetryError, SearchQuery, SkippedPost, ThumbnailCache,
    ThumbnailCard, ThumbnailSession, ThumbnailSource, download_post, search_posts,
};

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SessionDownloadError {
    #[error(transparent)]
    Selection(#[from] HiddenSelection),
    #[error(transparent)]
    Plan(#[from] DownloadPlanError),
}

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
    cooldown: Arc<Cooldown>,
}

struct FilteredSearch {
    query: SearchQuery,
    feed: Feed,
    page: Option<PageRequest>,
    before: Option<u64>,
    pending: Weak<()>,
    lifetime: watch::Sender<()>,
    size: NonZeroU32,
    viewport: Vec<VisiblePost>,
}

/// One provider result awaiting application to the search that requested it.
pub struct FilteredPage {
    request: Arc<()>,
    result: Option<Result<(PostPage, Option<u64>), ProviderError>>,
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
    fn new(
        provider: Arc<dyn Provider>,
        source: Arc<dyn ThumbnailSource>,
        cache: Arc<dyn ThumbnailCache>,
        preview_budget: Arc<Semaphore>,
        cooldown: Arc<Cooldown>,
    ) -> Self {
        Self {
            autocomplete: AutocompleteSession::with_cooldown(provider.clone(), cooldown.clone()),
            provider,
            filtered: None,
            thumbnails: ThumbnailSession::with_budget(
                source,
                cache,
                DEFAULT_CONCURRENCY,
                Some(preview_budget),
            ),
            cooldown,
        }
    }

    pub(crate) fn filtered_query(&self) -> &SearchQuery {
        &self
            .filtered
            .as_ref()
            .expect("a tab always has a filtered feed")
            .query
    }

    pub(crate) fn restart_filtered(&mut self, query: SearchQuery, reset_temporary: bool) {
        let state = self
            .filtered
            .as_ref()
            .expect("a tab always has a filtered feed");
        self.start_filtered(
            query,
            state.feed.rules().clone(),
            state.size,
            reset_temporary,
        )
        .expect("current rules belong to the same site");
    }

    pub(crate) fn reset_input(&mut self) {
        self.autocomplete.reset();
    }

    fn reset_ratings(&mut self, ratings: RatingSelection) {
        let mut query = self.filtered_query().clone();
        query.ratings = ratings;
        self.restart_filtered(query, true);
        self.reset_input();
    }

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
            before: None,
            pending: Weak::new(),
            lifetime: watch::channel(()).0,
            size,
            viewport: Vec::new(),
        });
        self.thumbnails.set_visible(&[]);
        Ok(())
    }

    pub fn filtered(&self) -> Option<&Feed> {
        self.filtered.as_ref().map(|state| &state.feed)
    }

    pub(crate) fn cancel_filtered_page(&mut self) {
        if let Some(state) = self.filtered.as_mut() {
            state.pending = Weak::new();
            state.lifetime.send_replace(());
        }
    }

    /// Fetch one page on demand. A dropped or failed request leaves the cursor retryable.
    pub fn request_filtered(
        &mut self,
    ) -> Option<impl Future<Output = FilteredPage> + Send + use<>> {
        let state = self.filtered.as_mut()?;
        let page = state.page?;
        let before = state.before;
        if state.pending.upgrade().is_some() {
            return None;
        }
        let request = Arc::new(());
        state.pending = Arc::downgrade(&request);
        let provider = Arc::clone(&self.provider);
        let query = state.query.clone();
        let mut lifetime = state.lifetime.subscribe();
        let cooldown = self.cooldown.clone();
        let search = async move {
            if matches!(&query.ratings, RatingSelection::Explicit(ratings) if ratings.is_empty()) {
                return Ok((PostPage::default(), None));
            }
            if let Some(error) = cooldown.blocked() {
                return Err(error);
            }
            let mut result = provider.search_feed(&query, page, before).await;
            match &mut result {
                Ok((posts, _)) => crate::search::retain_allowed_posts(posts, &query),
                Err(error) => cooldown.observe(error),
            }
            result
        };
        Some(async move {
            let result = tokio::select! {
                biased;
                _ = lifetime.changed() => None,
                result = search => Some(result),
            };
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
        let (result, before) = response.result.ok_or(FilteredSearchError::StalePage)??;
        state.before = before;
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

    pub fn retry_thumbnail(&mut self, selection: &VisiblePost) -> bool {
        self.filtered
            .as_ref()
            .and_then(|state| state.feed.resolve(selection))
            .is_some_and(|p| self.thumbnails.retry(&p.id))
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

/// Owns site sessions and a queue which survives site and account changes.
/// Create in-memory or disk-backed adapters before construction. Submit work on a Tokio runtime.
pub struct AppFacade {
    thumbnail_source: Arc<dyn ThumbnailSource>,
    cache: Arc<dyn ThumbnailCache>,
    original_source: Arc<dyn OriginalSource>,
    store: Arc<dyn QueueDownloadStore>,
    queue: DownloadQueue,
    site: Option<SiteSession>,
    pub(crate) tabs: HashMap<SessionId, Tab>,
    pub(crate) closed: std::collections::VecDeque<Tab>,
    preview_budget: Arc<Semaphore>,
    cooldowns: HashMap<(SiteId, AccountScope), Arc<Cooldown>>,
}

impl TabSession {
    pub fn has_continuation(&self) -> bool {
        self.site
            .filtered
            .as_ref()
            .and_then(|f| f.page)
            .is_some_and(|p| p.number.get() > 1)
    }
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
            tabs: HashMap::new(),
            closed: Default::default(),
            preview_budget: Arc::new(Semaphore::new(DEFAULT_CONCURRENCY.get())),
            cooldowns: HashMap::new(),
        }
    }

    /// Replace the current input and viewport, including when switching accounts on one site.
    pub fn open_site(&mut self, provider: Arc<dyn Provider>) -> &mut SiteSession {
        self.site.insert(SiteSession::new(
            provider,
            self.thumbnail_source.clone(),
            self.cache.clone(),
            self.preview_budget.clone(),
            Arc::default(),
        ))
    }

    /// Keep a background tab without constructing its provider or touching storage.
    pub fn create_session(&mut self, site: SiteId, query: SearchQuery) -> SessionId {
        let id = SessionId::new();
        self.tabs.insert(
            id,
            Tab {
                draft: SessionDraft { site, query },
                privacy: Privacy::Normal,
                suspended: None,
                background_since: None,
                generation: 1,
                session: None,
            },
        );
        id
    }

    pub fn create_private_session(&mut self, site: SiteId, query: SearchQuery) -> SessionId {
        let id = self.create_session(site, query);
        self.tabs.get_mut(&id).unwrap().privacy = Privacy::Private;
        id
    }
    /// Query component for opt-in download naming. None always omits the component.
    pub fn download_query(&self, id: SessionId) -> Option<Vec<crate::Tag>> {
        if self.privacy(id)? == Privacy::Private {
            return None;
        }
        Some(self.session_draft(id)?.query.tags)
    }
    pub fn privacy(&self, id: SessionId) -> Option<Privacy> {
        Some(self.tabs.get(&id)?.privacy)
    }
    pub fn tab_phase(&self, id: SessionId) -> Option<TabPhase> {
        let t = self.tabs.get(&id)?;
        Some(if t.can_unload() {
            if t.background_since.is_some() {
                TabPhase::Background
            } else {
                TabPhase::Active
            }
        } else if t.suspended.is_some() {
            TabPhase::Unloaded
        } else {
            TabPhase::Draft
        })
    }
    pub fn child_session(&mut self, parent: SessionId, tags: Vec<crate::Tag>) -> Option<SessionId> {
        let mut d = self.session_draft(parent)?;
        d.query.tags = tags;
        Some(match self.privacy(parent)? {
            Privacy::Normal => self.create_session(d.site, d.query),
            Privacy::Private => self.create_private_session(d.site, d.query),
        })
    }

    pub(crate) fn image(s: &TabSession) -> FeedImage {
        let state = s.site.filtered.as_ref().unwrap();
        FeedImage {
            posts: state.feed.posts(),
            next: state.page,
            selected: s.selected_post().cloned(),
            view: s.view.clone(),
            temporary: state.feed.temporary(),
        }
    }

    pub fn duplicate_session(&mut self, id: SessionId) -> Option<SessionId> {
        let tab = self.tabs.get(&id)?;
        let mut saved = tab
            .session
            .as_ref()
            .map(|s| Suspended {
                account: s.account,
                data: Arc::new(Self::image(s)),
                keep_reveal: false,
                pending_eviction: tab.privacy == Privacy::Normal,
            })
            .or_else(|| tab.suspended.clone());
        let copy = self.child_session(id, self.session_draft(id)?.query.tags)?;
        let t = self.tabs.get_mut(&copy)?;
        if let Some(snapshot) = &mut saved {
            snapshot.keep_reveal = false;
            if snapshot.pending_eviction {
                t.background_since = Some(tokio::time::Instant::now());
            }
        }
        t.suspended = saved;
        Some(copy)
    }

    pub fn session_draft(&self, id: SessionId) -> Option<SessionDraft> {
        let tab = self.tabs.get(&id)?;
        Some(SessionDraft {
            site: tab.draft.site.clone(),
            query: tab.session.as_ref().map_or_else(
                || tab.draft.query.clone(),
                |session| session.site.filtered_query().clone(),
            ),
        })
    }

    /// Activate a draft without starting its first page. The caller constructs the provider
    /// on demand and supplies the resolved ratings in the draft and the site's active rules.
    /// For an existing tab, apply current rules before accepting viewport updates.
    /// The provider stays open and the caller resubmits the current viewport.
    pub fn activate_session(
        &mut self,
        id: SessionId,
        account: AccountScope,
        rules: ActiveRules,
        size: NonZeroU32,
        provider: impl FnOnce(&SiteId) -> Result<Arc<dyn Provider>, ProviderError>,
    ) -> Result<&mut TabSession, SessionError> {
        let tab = self.tabs.get_mut(&id).ok_or(SessionError::Unknown)?;
        if rules.site() != &tab.draft.site {
            return Err(SessionError::WrongSite);
        }
        match &mut tab.session {
            Some(session) => {
                if session.account != account {
                    return Err(SessionError::AccountChanged);
                }
                session.replace_filtered_rules(rules);
                tab.background_since = None;
                session.foreground();
                Ok(session)
            }
            dormant => {
                let provider = provider(&tab.draft.site)?;
                if provider.site_id() != &tab.draft.site {
                    return Err(SessionError::WrongSite);
                }
                self.cooldowns.retain(|_, cooldown| {
                    Arc::strong_count(cooldown) > 1 || cooldown.blocked().is_some()
                });
                let cooldown = self
                    .cooldowns
                    .entry((tab.draft.site.clone(), account))
                    .or_default();
                let mut site = SiteSession::new(
                    provider,
                    self.thumbnail_source.clone(),
                    match tab.privacy {
                        Privacy::Normal => self.cache.clone(),
                        Privacy::Private => Arc::new(crate::thumbnails::PrivateCache::default()),
                    },
                    self.preview_budget.clone(),
                    cooldown.clone(),
                );
                site.start_filtered(tab.draft.query.clone(), rules, size, true)
                    .expect("provider and rules belong to the tab site");
                let mut session = TabSession::new(site, account, tab.generation);
                if let Some(saved) = tab.suspended.take().filter(|s| s.account == account)
                    && let Some(image) = saved.data.read()
                {
                    let state = session.site.filtered.as_mut().unwrap();
                    state.page = image.next;
                    if let Some(next) = state.page {
                        state.size = next.size;
                    }
                    state.feed.reveal(saved.keep_reveal && image.temporary);
                    state.feed.append(PostPage {
                        posts: image.posts,
                        ..Default::default()
                    });
                    session.view = image.view;
                    session.restore_focus(image.selected);
                }
                tab.background_since = None;
                Ok(dormant.insert(session))
            }
        }
    }

    pub fn session(&mut self, id: SessionId) -> Option<&mut TabSession> {
        self.tabs.get_mut(&id)?.session.as_mut()
    }

    pub fn background_session(&mut self, id: SessionId) -> bool {
        if let Some(session) = self.session(id) {
            session.background();
            self.tabs
                .get_mut(&id)
                .unwrap()
                .background_since
                .get_or_insert_with(tokio::time::Instant::now);
            return true;
        }
        false
    }

    pub fn close_session(&mut self, id: SessionId) -> bool {
        self.tabs.remove(&id).is_some()
    }

    /// Apply a resolved rating policy to all tabs of this site before any new page is published.
    pub fn set_site_ratings(&mut self, site: &SiteId, ratings: RatingSelection) -> usize {
        let mut changed = 0;
        for tab in self
            .tabs
            .values_mut()
            .chain(self.closed.iter_mut())
            .filter(|tab| &tab.draft.site == site)
        {
            let current = tab
                .session
                .as_ref()
                .map_or(&tab.draft.query.ratings, |session| {
                    &session.site.filtered_query().ratings
                });
            if current == &ratings {
                continue;
            }
            tab.suspended = None;
            tab.draft.query.ratings = ratings.clone();
            if let Some(session) = &mut tab.session {
                tab.generation = tab
                    .generation
                    .checked_add(1)
                    .expect("session generations exhausted");
                session.site.reset_ratings(ratings.clone());
                session.set_generation(tab.generation);
            }
            changed += 1;
        }
        changed
    }

    /// Return the affected tabs to drafts before opening a replacement account.
    pub fn invalidate_account(&mut self, site: &SiteId, account: AccountScope) -> usize {
        let mut changed = 0;
        for tab in self
            .tabs
            .values_mut()
            .chain(self.closed.iter_mut())
            .filter(|tab| &tab.draft.site == site)
        {
            if tab
                .session
                .as_ref()
                .is_some_and(|session| session.account == account)
            {
                tab.invalidate();
                changed += 1;
            } else if tab.suspended.as_ref().is_some_and(|s| s.account == account) {
                tab.suspended = None;
                changed += 1;
            }
        }
        changed
    }

    fn tab_selection(
        &self,
        id: SessionId,
        selection: &VisiblePost,
    ) -> Result<(&TabSession, SelectedPost), HiddenSelection> {
        let session = self
            .tabs
            .get(&id)
            .and_then(|tab| tab.session.as_ref())
            .ok_or(HiddenSelection)?;
        let post = session
            .feed()
            .resolve(selection)
            .cloned()
            .ok_or(HiddenSelection)?;
        Ok((session, SelectedPost(post)))
    }

    /// Compute the folder preselection without changing the library.
    pub fn session_bookmark_suggestions<S: crate::BookmarkStore>(
        &self,
        id: SessionId,
        selection: &VisiblePost,
        store: &S,
    ) -> Result<Vec<crate::BookmarkFolderId>, crate::SessionBookmarkError<S::Error>> {
        let (_, post) = self.tab_selection(id, selection)?;
        let rules = store.rules().map_err(crate::SessionBookmarkError::Store)?;
        Ok(crate::suggested_bookmark_folders(post.post(), &rules))
    }

    pub fn session_bookmark_post(
        &self,
        id: SessionId,
        selection: &VisiblePost,
    ) -> Result<Post, HiddenSelection> {
        Ok(self.tab_selection(id, selection)?.1.0)
    }

    /// Read only the tab's own preview without borrowing the facade during IO.
    /// The caller must resolve the selection again before committing the write.
    pub fn session_bookmark_preview(
        &self,
        id: SessionId,
        selection: &VisiblePost,
    ) -> Result<impl Future<Output = BookmarkPreview> + Send + use<>, HiddenSelection> {
        let (session, selected) = self.tab_selection(id, selection)?;
        Ok(session.site.thumbnails.cached_preview(selected.post()))
    }

    /// Save a confirmed selection using a ready preview or the tab’s own cache.
    pub async fn session_save_bookmark<S: crate::BookmarkStore>(
        &self,
        id: SessionId,
        selection: &VisiblePost,
        store: &mut S,
        folders: &[crate::BookmarkFolderId],
        original: Option<crate::BookmarkOriginal>,
    ) -> Result<crate::BookmarkSaveOutcome, crate::SessionBookmarkError<S::Error>> {
        let thumbnail = self.session_bookmark_preview(id, selection)?.await?;
        let (_, selected) = self.tab_selection(id, selection)?;
        let post = selected.post();
        let added = store
            .save(post, folders, thumbnail.as_deref())
            .map_err(crate::SessionBookmarkError::Store)?;
        let original = original.filter(|_| added).map(|mut settings| {
            settings.options.quality = crate::DownloadQuality::Original;
            self.session_enqueue_planned(id, selection, settings.options, settings.clock)
        });
        Ok(crate::BookmarkSaveOutcome { added, original })
    }

    pub fn session_enqueue(
        &self,
        id: SessionId,
        selection: &VisiblePost,
    ) -> Result<JobId, HiddenSelection> {
        let (_, post) = self.tab_selection(id, selection)?;
        Ok(self.queue.enqueue_to(
            post.0,
            self.store.clone(),
            self.privacy(id).ok_or(HiddenSelection)?,
        ))
    }

    pub fn session_enqueue_planned(
        &self,
        id: SessionId,
        selection: &VisiblePost,
        options: DownloadOptions,
        clock: DownloadClock,
    ) -> Result<JobId, SessionDownloadError> {
        let (_, post) = self.tab_selection(id, selection)?;
        Ok(self.queue.enqueue_planned_to(
            post.0,
            options,
            self.download_query(id),
            clock,
            self.store.clone(),
            self.privacy(id).ok_or(HiddenSelection)?,
        )?)
    }

    pub fn session_download_preview(
        &self,
        id: SessionId,
        selection: &VisiblePost,
        options: &DownloadOptions,
        date: Option<DownloadDate>,
    ) -> Result<DownloadPreview, SessionDownloadError> {
        let (_, post) = self.tab_selection(id, selection)?;
        Ok(options.preview(post.post(), self.download_query(id).as_deref(), date)?)
    }

    pub fn session_enqueue_batch<'a>(
        &self,
        id: SessionId,
        selections: impl IntoIterator<Item = Option<&'a VisiblePost>>,
        options: DownloadOptions,
        clock: DownloadClock,
    ) -> Vec<BatchEnqueue> {
        let feed = self
            .tabs
            .get(&id)
            .and_then(|tab| tab.session.as_ref())
            .map(TabSession::feed);
        let posts: Vec<_> = selections
            .into_iter()
            .map(|selection| feed?.resolve(selection?).cloned())
            .collect();
        self.queue.enqueue_batch(
            posts,
            options,
            self.download_query(id),
            clock,
            self.store.clone(),
            self.privacy(id).unwrap_or(Privacy::Private),
        )
    }

    pub fn session_download(
        &self,
        id: SessionId,
        selection: &VisiblePost,
    ) -> Result<
        impl Future<Output = Result<DownloadedPost, DownloadError>> + Send + use<>,
        HiddenSelection,
    > {
        let (_, post) = self.tab_selection(id, selection)?;
        let source = self.original_source.clone();
        let store = self.store.clone();
        let privacy = self.privacy(id).ok_or(HiddenSelection)?;
        Ok(async move {
            crate::download::download_with_privacy(
                post.post(),
                source.as_ref(),
                store.as_ref(),
                privacy,
            )
            .await
        })
    }

    pub fn session_viewer_image(
        &self,
        id: SessionId,
        selection: &VisiblePost,
        step: crate::ViewerStep,
    ) -> Result<
        impl Future<Output = Option<Result<crate::ViewerImage, crate::ViewerError>>> + Send + use<>,
        HiddenSelection,
    > {
        self.session_media(id, selection, step, move |body| step.read(body))
    }

    pub fn session_media<
        T: Send,
        F: Future<Output = Result<T, crate::ViewerError>> + Send,
        Reader: FnOnce(Box<dyn crate::OriginalBody>) -> F + Send,
    >(
        &self,
        id: SessionId,
        selection: &VisiblePost,
        step: crate::ViewerStep,
        read: Reader,
    ) -> Result<
        impl Future<Output = Option<Result<T, crate::ViewerError>>> + Send + use<T, F, Reader>,
        HiddenSelection,
    > {
        let (_, post) = self.tab_selection(id, selection)?;
        let mut revoked = selection.revoked();
        let load = self.read_post_media(post.post(), step, read);
        Ok(async move {
            tokio::select! {
                biased;
                _=revoked.changed()=>None,
                result=load=>matches!(revoked.has_changed(),Ok(false)).then_some(result),
            }
        })
    }

    /// Build a media read for a post already authorized by the caller.
    pub fn read_post_media<
        T: Send,
        F: Future<Output = Result<T, crate::ViewerError>> + Send,
        Reader: FnOnce(Box<dyn crate::OriginalBody>) -> F + Send,
    >(
        &self,
        post: &Post,
        step: crate::ViewerStep,
        read: Reader,
    ) -> impl Future<Output = Result<T, crate::ViewerError>> + Send + use<T, F, Reader> {
        let source = self.original_source.clone();
        let url = step.url(post).map(str::to_owned);
        async move {
            let url = url.ok_or(crate::ViewerError::Invalid)?;
            read(source.open(&url).await?.body).await
        }
    }

    pub fn session_sample(
        &self,
        id: SessionId,
        selection: &VisiblePost,
    ) -> Result<Option<impl Future<Output = FilteredSample> + Send + use<>>, HiddenSelection> {
        Ok(self
            .session_panel_previews(id, selection, crate::PanelPreviewQuality::Sample)?
            .next()
            .map(|(_, load)| load))
    }

    pub fn session_panel_previews(
        &self,
        id: SessionId,
        selection: &VisiblePost,
        quality: crate::PanelPreviewQuality,
    ) -> Result<
        impl Iterator<
            Item = (
                crate::ViewerStep,
                impl Future<Output = FilteredSample> + Send + use<>,
            ),
        > + use<>,
        HiddenSelection,
    > {
        let (session, post) = self.tab_selection(id, selection)?;
        let focus = session.focus_lease(selection)?;
        let revoked = selection.revoked();
        let candidates = quality.renditions(post.post()).collect::<Vec<_>>();
        let mut loads = Vec::with_capacity(candidates.len());
        for (step, url) in candidates {
            let load = self.fetch_panel_image(url.to_owned());
            let mut focus = focus.clone();
            let mut revoked = revoked.clone();
            loads.push((step, async move {
                tokio::select! {
                    biased;
                    _ = focus.changed() => None,
                    _ = revoked.changed() => None,
                    result = load => {
                        let current = matches!(focus.has_changed(), Ok(false))
                            && matches!(revoked.has_changed(), Ok(false));
                        current.then_some(result)
                    },
                }
            }));
        }
        Ok(loads.into_iter())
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
                result=sample=>matches!(revoked.has_changed(), Ok(false)).then_some(result),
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
        Some(self.fetch_panel_image(selected.post().sample_url()?.to_owned()))
    }

    fn fetch_panel_image(
        &self,
        url: String,
    ) -> impl Future<Output = Result<Vec<u8>, crate::ThumbnailError>> + Send + use<> {
        let source = self.thumbnail_source.clone();
        let budget = self.preview_budget.clone();
        async move {
            let _slot = budget.acquire().await.expect("preview budget stays open");
            match source.fetch(&url).await? {
                bytes if bytes.is_empty() => Err(crate::ThumbnailError::Empty),
                bytes if bytes.len() > crate::MAX_THUMBNAIL_BYTES => {
                    Err(crate::ThumbnailError::TooLarge)
                }
                bytes => Ok(bytes),
            }
        }
    }

    /// Prepare bounded image loads for a post already authorized by the caller.
    pub fn bookmark_image_loads(
        &self,
        post: &Post,
        quality: crate::PanelPreviewQuality,
    ) -> impl Iterator<
        Item = impl Future<Output = Result<Vec<u8>, crate::ThumbnailError>> + Send + use<>,
    > + use<> {
        let renditions = quality.renditions(post).map(|(_, url)| url);
        renditions
            .chain(post.preview_url())
            .map(|url| self.fetch_panel_image(url.to_owned()))
            .collect::<Vec<_>>()
            .into_iter()
    }

    /// The caller checks bookmark membership and current ratings before enqueueing.
    pub fn enqueue_bookmarked_post(
        &self,
        post: Post,
        options: DownloadOptions,
        clock: DownloadClock,
    ) -> Result<JobId, DownloadPlanError> {
        self.enqueue_bookmark_with_privacy(post, options, clock, Privacy::Normal)
    }

    pub fn enqueue_bookmark_with_privacy(
        &self,
        post: Post,
        options: DownloadOptions,
        clock: DownloadClock,
        privacy: Privacy,
    ) -> Result<JobId, DownloadPlanError> {
        self.queue
            .enqueue_planned_to(post, options, None, clock, self.store.clone(), privacy)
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
            .enqueue_to(post.post().clone(), self.store.clone(), Privacy::Normal)
    }

    pub fn library_candidate(&self, job: JobId) -> Option<(Arc<Post>, crate::SavedFile)> {
        self.queue.library_candidate(job)
    }

    pub fn mark_in_library(&self, job: JobId) {
        self.queue.mark_in_library(job);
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
