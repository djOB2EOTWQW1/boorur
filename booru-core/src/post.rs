use crate::{Rating, SiteId, Tag};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PostId {
    pub site: SiteId,
    pub number: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DownloadUnavailable {
    #[error("missing original URL")]
    MissingOriginalUrl,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Post {
    pub id: PostId,
    pub tags: Vec<Tag>,
    pub rating: Rating,
    preview_url: Option<String>,
    sample_url: Option<String>,
    original_url: Option<String>,
}

impl Post {
    pub fn new(
        id: PostId,
        tags: Vec<Tag>,
        rating: Rating,
        preview_url: Option<String>,
        original_url: Option<String>,
    ) -> Self {
        Self {
            id,
            tags,
            rating,
            preview_url: preview_url.filter(|url| !url.trim().is_empty()),
            sample_url: None,
            original_url: original_url.filter(|url| !url.trim().is_empty()),
        }
    }

    /// Optional display rendition supplied by search. Not part of downloaded file metadata.
    pub fn with_sample(mut self, url: Option<String>) -> Self {
        self.sample_url = url.filter(|url| {
            let url = url.trim();
            !url.is_empty()
                && [self.preview_url(), self.original_url.as_deref()]
                    .into_iter()
                    .flatten()
                    .all(|other| other.trim() != url)
        });
        self
    }

    pub fn sample_url(&self) -> Option<&str> {
        self.sample_url.as_deref()
    }

    pub fn preview_url(&self) -> Option<&str> {
        self.preview_url.as_deref()
    }

    pub fn download_url(&self) -> Result<&str, DownloadUnavailable> {
        self.original_url
            .as_deref()
            .ok_or(DownloadUnavailable::MissingOriginalUrl)
    }
}
