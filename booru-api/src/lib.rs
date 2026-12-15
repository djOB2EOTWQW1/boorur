//! Site-specific conversions into domain models.

pub mod danbooru;
mod error;
#[cfg(feature = "fake")]
pub mod fake;
mod response;
pub mod yandere;

pub use error::RatingMappingError;
pub mod thumbnails;
