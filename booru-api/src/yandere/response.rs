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

pub(super) fn posts(
    site: &SiteId,
    bytes: &[u8],
    size: NonZeroU32,
) -> Result<PostPage, ProviderError> {
    response::posts(site, bytes, size, super::map_rating, |row| {
        let media = response::video_metadata_from_file_ext(&row);
        let row: PostRow = serde_json::from_value(row)?;
        Ok(PostFields {
            id: row.id,
            tags: row.tags,
            preview_url: row.preview_url,
            sample_url: row.sample_url,
            file_url: row.file_url,
            media,
        })
    })
}

#[derive(Deserialize)]
struct TagRow {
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
            name: row.name,
            count: row.count,
        }),
        prefix,
        limit,
    )
}
