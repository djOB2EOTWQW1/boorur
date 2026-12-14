//! Domain models shared by booru adapters and clients.

mod site;
mod tag;

pub use site::{InvalidSiteId, SiteId};
pub use tag::{Tag, TagError};
