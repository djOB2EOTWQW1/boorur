use std::num::NonZeroU32;

use async_trait::async_trait;
use thiserror::Error;

use crate::{Post, SearchQuery, SiteId, Tag};

/// Page numbers start at one. Adapters translate them to the site's convention.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PageRequest {
    pub number: NonZeroU32,
    pub size: NonZeroU32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkipReason {
    /// The raw site code, including an empty string, for diagnostics.
    UnknownRating { code: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedPost {
    /// Site-local post number, when the response supplied a usable ID.
    pub id: Option<u64>,
    pub reason: SkipReason,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PostPage {
    pub posts: Vec<Post>,
    pub skipped: Vec<SkippedPost>,
    /// Continuation of the source page, even if every post was skipped.
    pub has_next: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagSuggestion {
    pub name: Tag,
    /// None means the site did not supply a count. Zero is a known count.
    pub post_count: Option<u64>,
}

/// Failure of the whole call. Per-post diagnostics are returned in the page.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum ProviderError {
    #[error("provider request failed: {0}")]
    RequestFailed(String),
}

#[async_trait]
pub trait Provider: Send + Sync {
    fn site_id(&self) -> &SiteId;

    async fn search(
        &self,
        query: &SearchQuery,
        page: PageRequest,
    ) -> Result<PostPage, ProviderError>;

    /// Returns at most `limit` suggestions in the provider's ranking order.
    async fn suggest_tags(
        &self,
        prefix: &str,
        limit: NonZeroU32,
    ) -> Result<Vec<TagSuggestion>, ProviderError>;
}
