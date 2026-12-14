//! Domain models shared by booru adapters and clients.

mod capabilities;
mod post;
mod provider;
mod rating;
mod search;
mod site;
mod tag;

pub use capabilities::{LimitParameter, SearchTagLimit, SiteCapabilities};
pub use post::{DownloadUnavailable, Post, PostId};
pub use provider::{
    PageRequest, PostPage, Provider, ProviderError, SkipReason, SkippedPost, TagSuggestion,
};
pub use rating::{Rating, RatingSelection};
pub use search::{SearchQuery, search_posts};
pub use site::{InvalidSiteId, SiteId};
pub use tag::{Tag, TagError};
