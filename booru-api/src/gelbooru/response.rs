use std::num::NonZeroU32;

use crate::response::{self, PostFields, TagFields};
use booru_core::{PageRequest, PostPage, ProviderError, SiteId, TagSuggestion};
use reqwest::Url;
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
struct Attributes {
    count: u64,
    offset: u64,
}

#[derive(Deserialize)]
struct Posts {
    #[serde(rename = "@attributes")]
    meta: Attributes,
    #[serde(default)]
    post: Vec<Value>,
}

#[derive(Deserialize)]
struct PostRow {
    id: u64,
    tags: String,
    preview_url: Option<String>,
    sample_url: Option<String>,
    file_url: Option<String>,
    sample: Option<u8>,
}

fn invalid() -> ProviderError {
    ProviderError::InvalidResponse("invalid Gelbooru response".into())
}

fn media(value: Option<String>) -> Option<String> {
    value.filter(|v| {
        Url::parse(v).is_ok_and(|url| {
            crate::media::gelbooru_host(&url)
                && url.username().is_empty()
                && url.password().is_none()
                && !url.query_pairs().any(|(k, _)| {
                    k.eq_ignore_ascii_case("api_key") || k.eq_ignore_ascii_case("user_id")
                })
        })
    })
}

pub(super) fn posts(
    site: &SiteId,
    bytes: &[u8],
    page: PageRequest,
) -> Result<PostPage, ProviderError> {
    let Posts { meta, post } = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    let len = post.len() as u64;
    if meta.offset != u64::from(page.number.get() - 1) * u64::from(page.size.get())
        || (len == 0 && meta.offset < meta.count)
    {
        return Err(invalid());
    }
    let mut result = response::post_rows(site, post, page.size, super::map_rating, |row| {
        let row: PostRow = serde_json::from_value(row)?;
        Ok(PostFields {
            id: row.id,
            tags: row.tags,
            preview_url: media(row.preview_url),
            sample_url: media(row.sample_url).filter(|_| row.sample != Some(0)),
            file_url: media(row.file_url),
        })
    })
    .map_err(|_| invalid())?;
    result.has_next = meta.offset.saturating_add(len) < meta.count;
    Ok(result)
}

#[derive(Deserialize)]
struct Tags {
    #[serde(rename = "@attributes")]
    meta: Attributes,
    #[serde(default)]
    tag: Vec<TagRow>,
}
#[derive(Deserialize)]
struct TagRow {
    name: String,
    count: Option<u64>,
}

pub(super) fn suggestions(
    bytes: &[u8],
    prefix: &str,
    limit: NonZeroU32,
) -> Result<Vec<TagSuggestion>, ProviderError> {
    let Tags { meta, tag } = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    if tag.is_empty() && meta.count > 0 {
        return Err(invalid());
    }
    response::suggestions(
        tag.into_iter().map(|row| TagFields {
            name: row.name,
            count: row.count,
        }),
        prefix,
        limit,
    )
}
