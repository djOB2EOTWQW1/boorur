//! Application-owned tabs. A draft can exist without a provider or media workers.

use std::{
    num::NonZeroU32,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use tokio::{sync::watch, time::Instant};

use crate::{
    AutocompleteState, FilteredPage, FilteredPageSummary, FilteredSearchError, HiddenSelection,
    PostId, ProviderError, SearchQuery, SiteId, SiteSession, Tag, ThumbnailCard,
    blacklist::ActiveRules,
    visibility::{Feed, VisiblePost},
};

static NEXT_SESSION: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct SessionId(u64);

impl SessionId {
    pub(crate) fn new() -> Self {
        Self(
            NEXT_SESSION
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
                .expect("session identifiers exhausted"),
        )
    }
}

/// A process-local identity supplied by the caller. Authenticated identities
/// use an opaque number and never contain account credentials.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum AccountScope {
    Anonymous,
    Authenticated(u64),
}

#[derive(Default)]
pub(crate) struct Cooldown(Mutex<Option<(Instant, Duration)>>);

impl Cooldown {
    fn remaining(value: Option<(Instant, Duration)>) -> Duration {
        value.map_or(Duration::ZERO, |(start, duration)| {
            duration.saturating_sub(start.elapsed())
        })
    }

    pub fn blocked(&self) -> Option<ProviderError> {
        let delay = Self::remaining(*self.0.lock().unwrap());
        (!delay.is_zero()).then_some(ProviderError::RateLimited {
            retry_after: Some(delay),
        })
    }

    pub fn observe(&self, error: &ProviderError) {
        let delay = match error {
            ProviderError::RateLimited {
                retry_after: Some(delay),
            }
            | ProviderError::Http {
                retry_after: Some(delay),
                ..
            } => *delay,
            _ => return,
        };
        let mut value = self.0.lock().unwrap();
        if delay > Self::remaining(*value) {
            *value = Some((Instant::now(), delay));
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SessionDraft {
    pub site: SiteId,
    pub query: SearchQuery,
}

#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("unknown session")]
    Unknown,
    #[error("site does not match the session")]
    WrongSite,
    #[error("invalidate the previous account before activating this session")]
    AccountChanged,
    #[error(transparent)]
    Provider(#[from] ProviderError),
}

pub(crate) struct Tab {
    pub draft: SessionDraft,
    pub privacy: crate::Privacy,
    pub suspended: Option<crate::tab_state::Suspended>,
    pub background_since: Option<Instant>,
    pub generation: u64,
    pub session: Option<TabSession>,
}

impl Tab {
    pub fn can_unload(&self) -> bool {
        self.session.is_some() || self.suspended.as_ref().is_some_and(|s| s.pending_eviction)
    }
    pub fn invalidate(&mut self) {
        if let Some(session) = self.session.take() {
            self.draft.query = session.site.filtered_query().clone();
            self.generation = self
                .generation
                .checked_add(1)
                .expect("session generations exhausted");
        }
    }
}

/// A live tab exposes the filtered API only. Its permissions cannot be used in a different tab.
pub struct TabSession {
    pub(crate) site: SiteSession,
    pub(crate) account: AccountScope,
    generation: u64,
    pub view: crate::TabView,
    foreground: bool,
    selected: Option<PostId>,
    focus: Option<VisiblePost>,
    focus_revocation: watch::Sender<()>,
}

impl TabSession {
    pub(crate) fn new(site: SiteSession, account: AccountScope, generation: u64) -> Self {
        Self {
            site,
            account,
            generation,
            view: Default::default(),
            foreground: true,
            selected: None,
            focus: None,
            focus_revocation: watch::channel(()).0,
        }
    }

    /// Lifetime of the account and rating context. Each search inside that
    /// context binds its pages and selections to its own feed.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn feed(&self) -> &Feed {
        self.site
            .filtered()
            .expect("a tab always has a filtered feed")
    }

    /// Replace the search under the tab's current site rating policy and rules.
    pub fn start_search(&mut self, tags: Vec<Tag>, reset_temporary: bool) {
        let query = SearchQuery {
            tags,
            ratings: self.site.filtered_query().ratings.clone(),
        };
        self.view.anchor = None;
        self.view.offset = 0;
        self.view.panel_open = self.view.pinned;
        self.site.restart_filtered(query, reset_temporary);
        self.site.reset_input();
        self.clear_selection();
    }

    /// May identify a hidden post. Media still requires a selection from the active feed.
    pub fn selected_post(&self) -> Option<&PostId> {
        self.selected.as_ref()
    }

    /// Revoke the outstanding request but retain the cursor for an immediate retry.
    pub fn cancel_page(&mut self) {
        self.site.cancel_filtered_page();
    }

    pub fn request_filtered(
        &mut self,
    ) -> Option<impl Future<Output = FilteredPage> + Send + use<>> {
        self.site.request_filtered()
    }

    pub fn finish_filtered(
        &mut self,
        page: FilteredPage,
    ) -> Result<FilteredPageSummary, FilteredSearchError> {
        self.site.finish_filtered(page)
    }

    pub fn reveal_filtered(&mut self, temporary: bool) {
        self.site.reveal_filtered(temporary);
        self.refresh_focus();
    }

    pub fn replace_filtered_rules(&mut self, rules: ActiveRules) -> bool {
        let updated = self.site.replace_filtered_rules(rules);
        if updated {
            self.refresh_focus();
        }
        updated
    }

    pub fn set_input(&mut self, prefix: &str, limit: Option<NonZeroU32>) {
        self.site.set_input(prefix, limit);
    }

    /// Release borrowed snapshots before commands, closing the tab, or awaiting changes.
    pub fn suggestions(&self) -> watch::Receiver<AutocompleteState> {
        self.site.suggestions()
    }

    /// Release borrowed snapshots before commands, closing the tab, or awaiting changes.
    pub fn thumbnails(&self) -> watch::Receiver<Vec<ThumbnailCard>> {
        self.site.thumbnails()
    }

    pub fn retry_thumbnail(&mut self, selection: &VisiblePost) -> bool {
        self.foreground && self.site.retry_thumbnail(selection)
    }
    pub fn set_filtered_visible(&mut self, posts: &[VisiblePost]) -> Result<(), HiddenSelection> {
        if !self.foreground && !posts.is_empty() {
            return Err(HiddenSelection);
        }
        self.site.set_filtered_visible(posts)
    }

    pub fn set_focus(&mut self, selection: Option<&VisiblePost>) -> Result<(), HiddenSelection> {
        if let Some(selection) = selection {
            self.feed().resolve(selection).ok_or(HiddenSelection)?;
            if self
                .focus
                .as_ref()
                .is_some_and(|focus| focus.same_permission(selection))
            {
                return Ok(());
            }
        }
        self.clear_selection();
        self.selected = selection.map(|selection| selection.post().id.clone());
        self.focus = selection.cloned();
        Ok(())
    }

    pub(crate) fn restore_focus(&mut self, selected: Option<PostId>) {
        if let Some(id) = selected {
            let focus = self.feed().visible().find(|p| p.post().id == id);
            self.focus = focus;
            if self.focus.is_some() || self.feed().hidden(&id) {
                self.selected = Some(id);
            }
        }
    }

    fn clear_selection(&mut self) {
        self.selected = None;
        self.pause_focus();
    }

    /// Keep only the selected ID when an overlay takes over the viewport.
    pub fn pause_focus(&mut self) {
        self.focus = None;
        self.focus_revocation.send_replace(());
    }

    fn refresh_focus(&mut self) {
        if self
            .focus
            .as_ref()
            .is_some_and(|focus| self.feed().resolve(focus).is_none())
        {
            self.focus = None;
            self.focus_revocation.send_replace(());
        }
    }

    pub(crate) fn focus_lease(
        &self,
        selection: &VisiblePost,
    ) -> Result<watch::Receiver<()>, HiddenSelection> {
        if self.foreground
            && self
                .focus
                .as_ref()
                .is_some_and(|focus| focus.same_permission(selection))
        {
            Ok(self.focus_revocation.subscribe())
        } else {
            Err(HiddenSelection)
        }
    }

    pub(crate) fn background(&mut self) {
        self.foreground = false;
        self.focus_revocation.send_replace(());
        self.site
            .set_filtered_visible(&[])
            .expect("a tab always has a filtered feed");
    }

    pub(crate) fn foreground(&mut self) {
        self.foreground = true;
    }

    pub(crate) fn set_generation(&mut self, generation: u64) {
        self.generation = generation;
        self.clear_selection();
    }
}
