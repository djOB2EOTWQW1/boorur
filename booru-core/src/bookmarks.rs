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
