use booru_core::{PostPage, ProviderError, SiteId, TagSuggestion};
use serde::Deserialize;
use std::num::NonZeroU32;

use crate::response::{self, PostFields, Required, TagFields};

#[derive(Deserialize)]
struct PostRow {
    id: u64,
    #[serde(default)]
    tags: Required<String>,
    preview_url: Option<String>,
    sample_url: Option<String>,
    file_url: Option<String>,
}

pub(crate) fn posts(
    site: &SiteId,
    bytes: &[u8],
    size: NonZeroU32,
) -> Result<PostPage, ProviderError> {
    // Moebooru v2 sends a page-wide tag dictionary. Older servers return a bare array.
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Page {
        V2 {
            posts: Vec<serde_json::Value>,
            #[serde(default)]
            tags: serde_json::Value,
        },
        Legacy(Vec<serde_json::Value>),
    }
    let (posts, categories) = match serde_json::from_slice(bytes).map_err(response::json_error)? {
        Page::V2 { posts, tags } => (posts, tags),
        Page::Legacy(posts) => (posts, serde_json::Value::Null),
    };
    let mut page = response::post_rows(site, posts, size, super::map_rating, |row| {
        let media = response::video_metadata_from_file_ext(&row);
        let row: PostRow = serde_json::from_value(row)?;
        Ok(PostFields {
            categories: Default::default(),
            id: row.id,
            tags: row.tags,
            preview_url: row.preview_url,
            sample_url: row.sample_url,
            file_url: row.file_url,
            media,
        })
    })?;
    if let Some(types) = categories.as_object() {
        for tag in page.posts.iter_mut().flat_map(|p| &mut p.tags) {
            tag.category = types
                .get(tag.as_str())
                .and_then(|v| response::category(v, true));
        }
    }
    Ok(page)
}

#[derive(Deserialize)]
struct TagRow {
    #[serde(default, rename = "type")]
    kind: serde_json::Value,
    #[serde(default)]
    name: Required<String>,
    count: Option<u64>,
}

pub(super) fn suggestions(
    bytes: &[u8],
    prefix: &str,
    limit: NonZeroU32,
) -> Result<Vec<TagSuggestion>, ProviderError> {
    let rows: Vec<TagRow> = serde_json::from_slice(bytes).map_err(response::json_error)?;
    response::suggestions(
        rows.into_iter().map(|row| TagFields {
            category: response::category(&row.kind, true),
            name: row.name,
            count: row.count,
        }),
        prefix,
        limit,
    )
}
