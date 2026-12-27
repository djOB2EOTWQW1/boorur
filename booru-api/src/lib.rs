//! Site-specific conversions into domain models.

pub mod danbooru;
pub mod download;
mod error;
#[cfg(feature = "fake")]
pub mod fake;
pub mod gelbooru;
mod media;
mod response;
pub mod yandere;

pub use error::RatingMappingError;
pub mod playback;
pub mod thumbnails;

use std::sync::atomic::{AtomicU64, Ordering};
static REQUESTS: AtomicU64 = AtomicU64::new(0);
static MEDIA: AtomicU64 = AtomicU64::new(0);
/// Request attempts, including cancelled ones. Never retain origin or request data.
pub fn request_counts() -> (u64, u64) {
    (
        REQUESTS.load(Ordering::Relaxed),
        MEDIA.load(Ordering::Relaxed),
    )
}
fn count_request(media: bool) {
    if media { &MEDIA } else { &REQUESTS }.fetch_add(1, Ordering::Relaxed);
}
