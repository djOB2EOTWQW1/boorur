//! Detached tab data never carries a live permission or provider.
use crate::{AccountScope, PageRequest, Post, PostId, SessionDraft};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Privacy {
    Normal,
    Private,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TabPhase {
    Draft,
    Active,
    Background,
    Unloaded,
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct TabView {
    pub anchor: Option<PostId>,
    pub offset: i64,
    pub panel_open: bool,
    pub pinned: bool,
    pub panel_width: Option<u32>,
    pub image_height: Option<u32>,
}

#[derive(Clone)]
pub struct FeedImage {
    pub posts: Vec<Post>,
    pub next: Option<PageRequest>,
    pub selected: Option<PostId>,
    pub view: TabView,
    pub temporary: bool,
}

pub trait SavedFeed: Send + Sync {
    fn read(&self) -> Option<FeedImage>;
}
impl SavedFeed for FeedImage {
    fn read(&self) -> Option<FeedImage> {
        Some(self.clone())
    }
}

#[derive(Clone)]
pub(crate) struct Suspended {
    pub account: AccountScope,
    pub data: Arc<dyn SavedFeed>,
}

pub struct OrdinaryTab {
    pub draft: SessionDraft,
    pub feed: Option<FeedImage>,
}

use crate::{AppFacade, SessionId};

impl AppFacade {
    /// Only ordinary anonymous results can cross a process boundary. AccountScope
    /// numbers have no meaning in a new process. Authenticated tabs retain the query.
    pub fn startup_tab(&self, id: SessionId) -> Option<OrdinaryTab> {
        let t = self.tabs.get(&id)?;
        if t.privacy == Privacy::Private {
            return None;
        }
        let mut feed = if let Some(s) = &t.session {
            (s.account == AccountScope::Anonymous).then(|| Self::image(s))
        } else {
            t.suspended
                .as_ref()
                .filter(|s| s.account == AccountScope::Anonymous)
                .and_then(|s| s.data.read())
        };
        if let Some(f) = &mut feed {
            f.temporary = false;
        }
        Some(OrdinaryTab {
            draft: self.session_draft(id)?,
            feed,
        })
    }

    /// Only for validated local startup data. Activate with current rules and account.
    pub fn restore_tab(&mut self, tab: OrdinaryTab) -> SessionId {
        let id = self.create_session(tab.draft.site, tab.draft.query);
        if let Some(feed) = tab.feed {
            self.tabs.get_mut(&id).unwrap().suspended = Some(Suspended {
                account: AccountScope::Anonymous,
                data: Arc::new(feed),
            });
        }
        id
    }

    /// Drop the live session only after a successful save. No storage callback
    /// receives private data, even temporarily.
    pub fn unload_session<E>(
        &mut self,
        id: SessionId,
        save: impl FnOnce(&FeedImage) -> Result<Arc<dyn SavedFeed>, E>,
    ) -> Result<bool, E> {
        let Some(tab) = self.tabs.get_mut(&id) else {
            return Ok(false);
        };
        let Some(session) = tab.session.as_ref() else {
            return Ok(false);
        };
        let image = Self::image(session);
        let data = match tab.privacy {
            Privacy::Private => Arc::new(image) as Arc<dyn SavedFeed>,
            Privacy::Normal => save(&image)?,
        };
        tab.suspended = Some(Suspended {
            account: session.account,
            data,
        });
        tab.invalidate();
        tab.background_since = None;
        Ok(true)
    }
}
