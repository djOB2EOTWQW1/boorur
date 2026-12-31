use std::num::NonZeroU32;
use std::time::{Duration, SystemTime};

use booru_core::{
    MediaFormat, MediaKind, MediaMetadata, Post, PostId, PostPage, ProviderError, SiteId,
    SkipReason, SkippedPost, Tag, TagSuggestion,
};
use reqwest::{Response, StatusCode, header::RETRY_AFTER};
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::RatingMappingError;
use booru_core::{Rating, ResponseIssue};

pub(crate) async fn body(response: Response) -> Result<Vec<u8>, ProviderError> {
    match response.status() {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(ProviderError::AccessDenied {
            status: Some(response.status().as_u16()),
        }),
        StatusCode::TOO_MANY_REQUESTS => {
            let retry_after = retry_after(&response);
            Err(ProviderError::RateLimited { retry_after })
        }
        status if status.is_success() => {
            // DAPI may label plain-text authorization errors as HTML.
            // Keep those bytes available to its authentication check.
            let html = crate::media::is_html(&response);
            let bytes = response
                .bytes()
                .await
                .map_err(crate::error::provider_transport)?;
            if html && bytes.trim_ascii_start().starts_with(b"<") {
                return Err(ProviderError::InvalidResponse(ResponseIssue::Html));
            }
            Ok(bytes.to_vec())
        }
        status => Err(ProviderError::Http {
            status: status.as_u16(),
            retry_after: retry_after(&response),
        }),
    }
}

pub(crate) fn retry_after(response: &Response) -> Option<Duration> {
    response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(retry_delay)
}

fn retry_delay(value: &str) -> Option<Duration> {
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }
    let deadline = httpdate::parse_http_date(value).ok()?;
    Some(
        deadline
            .duration_since(SystemTime::now())
            .unwrap_or_default(),
    )
}

/// Use with serde(default). Only an absent key becomes None. A present
/// value, including null, must deserialize as T without inspecting error text.
#[derive(Default)]
pub(crate) struct Required<T>(Option<T>);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Required<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::deserialize(deserializer).map(|value| Self(Some(value)))
    }
}

impl<T> Required<T> {
    pub(crate) fn get(self) -> Result<T, ProviderError> {
        self.0
            .ok_or(ProviderError::InvalidResponse(ResponseIssue::MissingField))
    }
}

pub(crate) struct PostFields {
    pub id: u64,
    pub tags: Required<String>,
    pub preview_url: Option<String>,
    pub sample_url: Option<String>,
    pub file_url: Option<String>,
    pub media: MediaMetadata,
}

pub(crate) fn video_metadata_from_file_ext(row: &Value) -> MediaMetadata {
    video_metadata_from_extension(row.get("file_ext").and_then(Value::as_str))
}

pub(crate) fn video_metadata_from_extension(extension: Option<&str>) -> MediaMetadata {
    let format = match extension {
        Some("mp4") => MediaFormat::Mp4,
        Some("webm") => MediaFormat::WebM,
        _ => return MediaMetadata::default(),
    };
    MediaMetadata {
        format: Some(format),
        kind: Some(MediaKind::Video),
        ..MediaMetadata::default()
    }
}

pub(crate) fn json_error(error: serde_json::Error) -> ProviderError {
    // Never format serde errors: an unexpected field may contain private data.
    ProviderError::InvalidResponse(if error.is_data() {
        ResponseIssue::Invalid
    } else {
        ResponseIssue::Decode
    })
}

fn invalid() -> ProviderError {
    ProviderError::InvalidResponse(ResponseIssue::Invalid)
}

pub(crate) fn posts(
    site: &SiteId,
    bytes: &[u8],
    size: NonZeroU32,
    map_rating: fn(&str) -> Result<Rating, RatingMappingError>,
    decode: impl Fn(Value) -> serde_json::Result<PostFields>,
) -> Result<PostPage, ProviderError> {
    let rows: Vec<Value> = serde_json::from_slice(bytes).map_err(json_error)?;
    post_rows(site, rows, size, map_rating, decode)
}

pub(crate) fn post_rows(
    site: &SiteId,
    rows: Vec<Value>,
    size: NonZeroU32,
    map_rating: fn(&str) -> Result<Rating, RatingMappingError>,
    decode: impl Fn(Value) -> serde_json::Result<PostFields>,
) -> Result<PostPage, ProviderError> {
    let max = size.get() as usize;
    if rows.len() > max {
        return Err(invalid());
    }
    let mut page = PostPage {
        has_next: rows.len() == max,
        ..PostPage::default()
    };
    for row in rows {
        if !row.is_object() {
            return Err(invalid());
        }
        let code = row
            .get("rating")
            .ok_or(ProviderError::InvalidResponse(ResponseIssue::MissingField))?
            .as_str()
            .ok_or_else(invalid)?;
        let rating = match map_rating(code) {
            Ok(rating) => rating,
            Err(error) => {
                page.skipped.push(SkippedPost {
                    id: row.get("id").and_then(Value::as_u64),
                    reason: SkipReason::UnknownRating { code: error.code },
                });
                continue;
            }
        };
        if row.get("id").is_none() {
            return Err(ProviderError::InvalidResponse(ResponseIssue::MissingField));
        }
        let fields = decode(row).map_err(json_error)?;
        let tags = fields
            .tags
            .get()?
            .split_whitespace()
            .map(Tag::new)
            .collect::<Result<_, _>>()
            .map_err(|_| invalid())?;
        let id = PostId {
            site: site.clone(),
            number: fields.id,
        };
        let mut post = Post::new(id, tags, rating, fields.preview_url, fields.file_url)
            .with_sample(fields.sample_url);
        post.media = fields.media;
        page.posts.push(post);
    }
    Ok(page)
}

pub(crate) struct TagFields {
    pub name: Required<String>,
    pub count: Option<u64>,
}

pub(crate) fn suggestions(
    rows: impl Iterator<Item = TagFields>,
    prefix: &str,
    limit: NonZeroU32,
) -> Result<Vec<TagSuggestion>, ProviderError> {
    let mut result = Vec::new();
    for row in rows {
        // Validate the entire response even when the visible prefix is full.
        let name = row.name.get()?;
        if result.len() < limit.get() as usize && name.starts_with(prefix) {
            result.push(TagSuggestion {
                category: None,
                name: Tag::new(&name).map_err(|_| invalid())?,
                post_count: row.count,
            });
        }
    }
    Ok(result)
}
