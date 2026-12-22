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
    pub layout: u8,
    pub card_size: Option<u32>,
    pub wrap_tags: bool,
    pub image_collapsed: bool,
    pub info_collapsed: bool,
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
    fn stored_bytes(&self) -> u64 {
        0
    }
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
    pub keep_reveal: bool,
    /// Ordinary copies and startup feeds can be evicted before activation.
    pub pending_eviction: bool,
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
        self.startup_snapshot(id, false)
    }
    pub fn startup_snapshot(&self, id: SessionId, keep: bool) -> Option<OrdinaryTab> {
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
            f.temporary &= keep && t.suspended.as_ref().is_none_or(|s| s.keep_reveal);
        }
        Some(OrdinaryTab {
            draft: self.session_draft(id)?,
            feed,
        })
    }

    /// Only for validated local startup data. Activate with current rules and account.
    pub fn restore_tab(&mut self, tab: OrdinaryTab) -> SessionId {
        self.restore_snapshot(tab, false)
    }
    pub fn restore_snapshot(&mut self, tab: OrdinaryTab, keep_reveal: bool) -> SessionId {
        let id = self.create_session(tab.draft.site, tab.draft.query);
        if let Some(feed) = tab.feed {
            let tab = self.tabs.get_mut(&id).unwrap();
            tab.background_since = Some(tokio::time::Instant::now());
            tab.suspended = Some(Suspended {
                keep_reveal,
                pending_eviction: true,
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
        if tab.privacy == Privacy::Normal
            && let Some(s) = tab.suspended.as_mut().filter(|s| s.pending_eviction)
        {
            let Some(image) = s.data.read() else {
                return Ok(false);
            };
            s.data = save(&image)?;
            s.pending_eviction = false;
            tab.background_since = None;
            return Ok(true);
        }
        let Some(session) = tab.session.as_ref() else {
            return Ok(false);
        };
        let image = Self::image(session);
        let data = match tab.privacy {
            Privacy::Private => Arc::new(image) as Arc<dyn SavedFeed>,
            Privacy::Normal => save(&image)?,
        };
        tab.suspended = Some(Suspended {
            keep_reveal: true,
            pending_eviction: false,
            account: session.account,
            data,
        });
        tab.invalidate();
        tab.background_since = None;
        Ok(true)
    }
}

use std::time::Duration;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnloadPolicy {
    pub idle: Option<Duration>,
    pub memory_bytes: Option<u64>,
}
impl Default for UnloadPolicy {
    fn default() -> Self {
        Self {
            idle: Some(Duration::from_secs(900)),
            memory_bytes: None,
        }
    }
}
impl UnloadPolicy {
    pub fn due(self, idle: Duration, used: u64) -> bool {
        self.idle.is_some_and(|limit| idle >= limit)
            || self.memory_bytes.is_some_and(|limit| used > limit)
    }
}

impl AppFacade {
    /// Process one candidate per measurement so pressure is rechecked after releasing memory.
    pub fn unload_candidate(&self, policy: UnloadPolicy, used: u64) -> Option<SessionId> {
        self.tabs
            .iter()
            .filter_map(|(&id, tab)| {
                let since = tab.background_since?;
                (tab.can_unload() && policy.due(since.elapsed(), used)).then_some((since, id))
            })
            .min_by_key(|(since, _)| *since)
            .map(|(_, id)| id)
    }
    pub fn loaded_except(&self, keep: SessionId) -> Vec<SessionId> {
        self.tabs
            .iter()
            .filter_map(|(&id, t)| (id != keep && t.can_unload()).then_some(id))
            .collect()
    }

    /// The caller unloads live ordinary tabs before moving them to the session stack.
    pub fn close_detached(&mut self, id: SessionId, limit: usize) -> bool {
        if self.privacy(id) == Some(Privacy::Private) || limit == 0 {
            if limit == 0 {
                self.closed.clear();
            }
            return self.close_session(id);
        }
        if self.tabs.get(&id).is_none_or(|t| t.can_unload()) {
            return false;
        }
        self.closed.push_front(self.tabs.remove(&id).unwrap());
        self.closed.truncate(limit);
        true
    }
    pub fn trim_closed(&mut self, budget: u64) -> bool {
        let mut left = budget;
        for (i, t) in self.closed.iter_mut().enumerate() {
            let size = t.suspended.as_ref().map_or(0, |s| s.data.stored_bytes());
            if size > left {
                if i == 0 {
                    t.suspended = None;
                    return true;
                }
                self.closed.truncate(i);
                break;
            }
            left -= size;
        }
        false
    }
    pub fn reopen_closed(&mut self) -> Option<SessionId> {
        let tab = self.closed.pop_front()?;
        let id = SessionId::new();
        self.tabs.insert(id, tab);
        Some(id)
    }
}
