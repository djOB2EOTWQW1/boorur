use std::num::NonZeroU32;

use crate::response::{self, PostFields, Required, TagFields};
use booru_core::{PageRequest, PostPage, ProviderError, SiteId, TagSuggestion};
use reqwest::Url;
use serde::Deserialize;
use serde_json::Value;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Attributes {
    count: Required<u64>,
    offset: Required<u64>,
}

#[derive(Deserialize)]
struct Posts {
    #[serde(default, rename = "@attributes")]
    meta: Attributes,
    #[serde(default)]
    post: Vec<Value>,
}

#[derive(Deserialize)]
struct PostRow {
    id: u64,
    #[serde(default)]
    tags: Required<String>,
    preview_url: Option<String>,
    sample_url: Option<String>,
    file_url: Option<String>,
    sample: Option<u8>,
}

fn invalid() -> ProviderError {
    ProviderError::InvalidResponse(booru_core::ResponseIssue::Invalid)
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

// DAPI's image field names the original file, independently of preview and sample URLs.
fn original_extension(row: &Value) -> Option<&str> {
    let name = row.get("image")?.as_str()?;
    if name.contains(['/', '\\', ':', '?', '#']) {
        return None;
    }
    let (stem, extension) = name.rsplit_once('.')?;
    (!stem.is_empty()).then_some(extension)
}

pub(crate) fn posts(
    site: &SiteId,
    bytes: &[u8],
    page: PageRequest,
) -> Result<PostPage, ProviderError> {
    let Posts { meta, post } = serde_json::from_slice(bytes).map_err(response::json_error)?;
    let count = meta.count.get()?;
    let offset = meta.offset.get()?;
    let len = post.len() as u64;
    if offset != u64::from(page.number.get() - 1) * u64::from(page.size.get())
        || (len == 0 && offset < count)
    {
        return Err(invalid());
    }
    let mut result = response::post_rows(site, post, page.size, super::map_rating, |row| {
        let extension = original_extension(&row).map(str::to_ascii_lowercase);
        let row: PostRow = serde_json::from_value(row)?;
        Ok(PostFields {
            categories: Default::default(),
            id: row.id,
            tags: row.tags,
            preview_url: media(row.preview_url),
            sample_url: media(row.sample_url).filter(|_| row.sample != Some(0)),
            file_url: media(row.file_url),
            media: response::video_metadata_from_extension(extension.as_deref()),
        })
    })?;
    result.has_next = offset.saturating_add(len) < count;
    Ok(result)
}

#[derive(Deserialize)]
struct Tags {
    #[serde(default, rename = "@attributes")]
    meta: Attributes,
    #[serde(default)]
    tag: Vec<TagRow>,
}
#[derive(Deserialize)]
struct TagRow {
    #[serde(default, rename = "type")]
    kind: serde_json::Value,
    #[serde(default)]
    name: Required<String>,
    count: Option<u64>,
}

pub(crate) fn suggestions(
    bytes: &[u8],
    prefix: &str,
    limit: NonZeroU32,
) -> Result<Vec<TagSuggestion>, ProviderError> {
    let Tags { meta, tag } = serde_json::from_slice(bytes).map_err(response::json_error)?;
    let count = meta.count.get()?;
    meta.offset.get()?;
    if tag.is_empty() && count > 0 {
        return Err(invalid());
    }
    response::suggestions(
        tag.into_iter().map(|row| TagFields {
            category: response::category(&row.kind, false),
            name: row.name,
            count: row.count,
        }),
        prefix,
        limit,
    )
}
