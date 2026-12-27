use std::num::NonZeroU32;
use std::time::Duration;

use async_trait::async_trait;
use thiserror::Error;

use crate::{LimitParameter, Post, SearchQuery, SiteCapabilities, SiteId, Tag};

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
    pub category: Option<crate::TagCategory>,
    /// None means the site did not supply a count. Zero is a known count.
    pub post_count: Option<u64>,
}

/// Failure of the whole call. Per-post diagnostics are returned in the page.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum ProviderError {
    #[error("provider request failed: {0}")]
    RequestFailed(String),
    #[error("unsupported provider operation: {operation}")]
    UnsupportedOperation { operation: &'static str },
    #[error("{parameter:?} limit is {maximum}, requested {requested}")]
    LimitExceeded {
        parameter: LimitParameter,
        maximum: NonZeroU32,
        requested: usize,
    },
    #[error("provider rate limit reached")]
    RateLimited { retry_after: Option<Duration> },
    #[error("provider returned HTTP {status}")]
    Http {
        status: u16,
        retry_after: Option<Duration>,
    },
    #[error("provider denied access")]
    AccessDenied { status: Option<u16> },
    #[error("transport error: {0}")]
    Transport(crate::TransportKind),
    #[error("invalid provider response: {0}")]
    InvalidResponse(crate::ResponseIssue),
}

#[async_trait]
pub trait Provider: Send + Sync {
    fn site_id(&self) -> &SiteId;

    fn capabilities(&self) -> SiteCapabilities {
        SiteCapabilities::default()
    }

    /// Fetches a source page. Use [`crate::search_posts`] for display or preview loading,
    /// since the server can return posts outside the requested rating selection.
    async fn search(
        &self,
        query: &SearchQuery,
        page: PageRequest,
    ) -> Result<PostPage, ProviderError>;

    /// Fetches one page of a sequential feed. A provider can return an ID boundary
    /// for the next request, calculated before display filters remove any posts.
    async fn search_feed(
        &self,
        query: &SearchQuery,
        page: PageRequest,
        _before: Option<u64>,
    ) -> Result<(PostPage, Option<u64>), ProviderError> {
        Ok((self.search(query, page).await?, None))
    }

    /// Returns at most `limit` suggestions in the provider's ranking order.
    async fn suggest_tags(
        &self,
        prefix: &str,
        limit: NonZeroU32,
    ) -> Result<Vec<TagSuggestion>, ProviderError>;
}
