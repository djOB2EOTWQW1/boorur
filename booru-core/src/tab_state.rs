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
