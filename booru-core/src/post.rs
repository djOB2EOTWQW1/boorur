use crate::{PostTag, Rating, SiteId, Tag};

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
    pub tags: Vec<PostTag>,
    pub media: MediaMetadata,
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
            tags: tags
                .into_iter()
                .map(|name| PostTag {
                    name,
                    category: None,
                })
                .collect(),
            media: MediaMetadata::default(),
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

/// Confirmed properties of the original. Never inferred from a URL or a preview.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MediaMetadata {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub size_bytes: Option<u64>,
    pub format: Option<MediaFormat>,
    pub kind: Option<MediaKind>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaFormat {
    Jpeg,
    Png,
    Gif,
    WebP,
    WebM,
    Mp4,
    Other(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Image,
    Animation,
    Video,
}
