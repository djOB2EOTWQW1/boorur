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
            original_url: original_url.filter(|url| !url.trim().is_empty()),
        }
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
