use std::num::NonZeroU32;
use std::time::{Duration, SystemTime};

use booru_core::{
    Post, PostId, PostPage, ProviderError, SiteId, SkipReason, SkippedPost, Tag, TagSuggestion,
};
use reqwest::{Response, StatusCode, header::RETRY_AFTER};
use serde_json::Value;

use crate::RatingMappingError;
use booru_core::Rating;

pub(crate) async fn body(response: Response) -> Result<Vec<u8>, ProviderError> {
    match response.status() {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(ProviderError::AccessDenied),
        StatusCode::TOO_MANY_REQUESTS => {
            let retry_after = retry_after(&response);
            Err(ProviderError::RateLimited { retry_after })
        }
        status if status.is_success() => response
            .bytes()
            .await
            .map(|b| b.to_vec())
            .map_err(|e| ProviderError::Transport(e.without_url().to_string())),
        status => Err(ProviderError::RequestFailed(format!("HTTP {status}"))),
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

pub(crate) struct PostFields {
    pub id: u64,
    pub tags: String,
    pub preview_url: Option<String>,
    pub sample_url: Option<String>,
    pub file_url: Option<String>,
}

pub(crate) fn invalid(error: impl std::fmt::Display) -> ProviderError {
    ProviderError::InvalidResponse(error.to_string())
}

pub(crate) fn posts(
    site: &SiteId,
    bytes: &[u8],
    size: NonZeroU32,
    map_rating: fn(&str) -> Result<Rating, RatingMappingError>,
    decode: impl Fn(Value) -> serde_json::Result<PostFields>,
) -> Result<PostPage, ProviderError> {
    let rows: Vec<Value> = serde_json::from_slice(bytes).map_err(invalid)?;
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
        return Err(invalid("received more posts than requested"));
    }
    let mut page = PostPage {
        has_next: rows.len() == max,
        ..PostPage::default()
    };
    for row in rows {
        let code = row
            .get("rating")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("missing or invalid post rating"))?;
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
        let fields = decode(row).map_err(invalid)?;
        let tags = fields
            .tags
            .split_whitespace()
            .map(Tag::new)
            .collect::<Result<_, _>>()
            .map_err(invalid)?;
        let id = PostId {
            site: site.clone(),
            number: fields.id,
        };
        page.posts.push(
            Post::new(id, tags, rating, fields.preview_url, fields.file_url)
                .with_sample(fields.sample_url),
        );
    }
    Ok(page)
}

pub(crate) struct TagFields {
    pub name: String,
    pub count: Option<u64>,
}

pub(crate) fn suggestions(
    rows: impl Iterator<Item = TagFields>,
    prefix: &str,
    limit: NonZeroU32,
) -> Result<Vec<TagSuggestion>, ProviderError> {
    rows.filter(|row| row.name.starts_with(prefix))
        .take(limit.get() as usize)
        .map(|row| {
            Ok(TagSuggestion {
                category: None,
                name: Tag::new(&row.name).map_err(invalid)?,
                post_count: row.count,
            })
        })
        .collect()
}
