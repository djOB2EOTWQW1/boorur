//! Domain models shared by booru adapters and clients.

mod post;
mod rating;
mod search;
mod site;
mod tag;

pub use post::{DownloadUnavailable, Post, PostId};
pub use rating::{Rating, RatingSelection};
pub use search::SearchQuery;
pub use site::{InvalidSiteId, SiteId};
pub use tag::{Tag, TagError};
