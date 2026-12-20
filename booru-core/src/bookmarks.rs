use crate::{Post, SiteId, Tag};
use std::collections::HashSet;
use thiserror::Error;

/// A stable identifier shared by the library and its portable representation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BookmarkFolderId(u128);

#[derive(Debug, Error)]
#[error("invalid bookmark folder identifier")]
pub struct InvalidBookmarkFolderId;

impl BookmarkFolderId {
    pub fn parse(value: &str) -> Result<Self, InvalidBookmarkFolderId> {
        if value.len() != 32
            || !value
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
        {
            return Err(InvalidBookmarkFolderId);
        }
        u128::from_str_radix(value, 16)
            .map(Self)
            .map_err(|_| InvalidBookmarkFolderId)
    }
}

impl std::fmt::Display for BookmarkFolderId {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "{:032x}", self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookmarkRule {
    pub folder: BookmarkFolderId,
    /// None matches posts from any site.
    pub site: Option<SiteId>,
    pub tag: Tag,
}

pub fn suggested_bookmark_folders(post: &Post, rules: &[BookmarkRule]) -> Vec<BookmarkFolderId> {
    let mut seen = HashSet::new();
    rules
        .iter()
        .filter(|rule| rule.site.as_ref().is_none_or(|site| site == &post.id.site))
        .filter(|rule| post.tags.iter().any(|tag| tag.name == rule.tag))
        .map(|rule| rule.folder)
        .filter(|folder| seen.insert(*folder))
        .collect()
}

/// Persistence used by the application's two bookmark actions.
pub trait BookmarkStore {
    type Error: std::error::Error;

    fn rules(&self) -> Result<Vec<BookmarkRule>, Self::Error>;

    /// Atomically save the snapshot and confirmed folders.
    /// True indicates this is the first insertion of the post.
    fn save(
        &mut self,
        post: &Post,
        folders: &[BookmarkFolderId],
        thumbnail: Option<&[u8]>,
    ) -> Result<bool, Self::Error>;
}

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum SessionBookmarkError<E: std::error::Error> {
    #[error(transparent)]
    Selection(#[from] crate::HiddenSelection),
    #[error(transparent)]
    Thumbnail(#[from] crate::ThumbnailCacheError),
    #[error("could not save or read bookmarks")]
    Store(#[source] E),
}

/// Supplied only when the user has enabled automatic Original downloads.
pub struct BookmarkOriginal {
    pub options: crate::DownloadOptions,
    pub clock: crate::DownloadClock,
}

#[derive(Debug)]
pub struct BookmarkSaveOutcome {
    pub added: bool,
    /// Queue rejection leaves the committed bookmark available.
    pub original: Option<Result<crate::JobId, crate::SessionDownloadError>>,
}
