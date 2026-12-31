use booru_core::{
    MediaFormat, MediaKind, MediaMetadata, PostPage, ProviderError, SiteId, TagSuggestion,
};
use serde::Deserialize;
use serde_json::Value;
use std::num::NonZeroU32;

use crate::response::{self, PostFields, Required, TagFields};

#[derive(Deserialize)]
struct PostRow {
    id: u64,
    #[serde(default)]
    tag_string: Required<String>,
    preview_file_url: Option<String>,
    large_file_url: Option<String>,
    file_url: Option<String>,
}

pub(super) fn posts(
    site: &SiteId,
    bytes: &[u8],
    size: NonZeroU32,
) -> Result<PostPage, ProviderError> {
    response::posts(site, bytes, size, super::map_rating, |row| {
        let format = match row.get("file_ext").and_then(Value::as_str) {
            Some("mp4") => Some(MediaFormat::Mp4),
            Some("webm") => Some(MediaFormat::WebM),
            _ => None,
        };
        let kind = format.as_ref().map(|_| MediaKind::Video);
        let row: PostRow = serde_json::from_value(row)?;
        Ok(PostFields {
            id: row.id,
            tags: row.tag_string,
            preview_url: row.preview_file_url,
            sample_url: row.large_file_url,
            file_url: row.file_url,
            media: MediaMetadata {
                format,
                kind,
                ..MediaMetadata::default()
            },
        })
    })
}

#[derive(Deserialize)]
struct TagRow {
    #[serde(default)]
    name: Required<String>,
    post_count: Option<u64>,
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
            count: row.post_count,
        }),
        prefix,
        limit,
    )
}
