use std::num::NonZeroU32;
use std::time::{Duration, SystemTime};

use booru_core::{
    Post, PostId, PostPage, ProviderError, SiteId, SkipReason, SkippedPost, Tag, TagSuggestion,
};
use reqwest::{Response, StatusCode, header::RETRY_AFTER};
use serde::Deserialize;
use serde_json::Value;

use super::map_rating;

pub(super) async fn body(response: Response) -> Result<Vec<u8>, ProviderError> {
    match response.status() {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(ProviderError::AccessDenied),
        StatusCode::TOO_MANY_REQUESTS => {
            let retry_after = response
                .headers()
                .get(RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(retry_delay);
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

#[derive(Deserialize)]
struct PostFields {
    id: u64,
    tags: String,
    preview_url: Option<String>,
    file_url: Option<String>,
}

fn invalid(error: impl std::fmt::Display) -> ProviderError {
    ProviderError::InvalidResponse(error.to_string())
}

pub(super) fn posts(
    site: &SiteId,
    bytes: &[u8],
    size: NonZeroU32,
) -> Result<PostPage, ProviderError> {
    let rows: Vec<Value> = serde_json::from_slice(bytes).map_err(invalid)?;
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
        let fields: PostFields = serde_json::from_value(row).map_err(invalid)?;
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
        page.posts.push(Post::new(
            id,
            tags,
            rating,
            fields.preview_url,
            fields.file_url,
        ));
    }
    Ok(page)
}

#[derive(Deserialize)]
struct TagFields {
    name: String,
    count: Option<u64>,
}

pub(super) fn suggestions(
    bytes: &[u8],
    prefix: &str,
    limit: NonZeroU32,
) -> Result<Vec<TagSuggestion>, ProviderError> {
    let rows: Vec<TagFields> = serde_json::from_slice(bytes).map_err(invalid)?;
    rows.into_iter()
        .filter(|row| row.name.starts_with(prefix))
        .take(limit.get() as usize)
        .map(|row| {
            Ok(TagSuggestion {
                name: Tag::new(&row.name).map_err(invalid)?,
                post_count: row.count,
            })
        })
        .collect()
}
