use booru_core::{PostPage, ProviderError, SiteId, TagSuggestion};
use serde::Deserialize;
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

pub(crate) fn posts(
    site: &SiteId,
    bytes: &[u8],
    size: NonZeroU32,
) -> Result<PostPage, ProviderError> {
    response::posts(site, bytes, size, super::map_rating, |row| {
        use booru_core::TagCategory::*;
        let mut categories = std::collections::HashMap::new();
        for (field, kind) in [
            ("tag_string_artist", Artist),
            ("tag_string_character", Character),
            ("tag_string_copyright", Copyright),
            ("tag_string_general", General),
            ("tag_string_meta", Meta),
        ] {
            if let Some(names) = row.get(field).and_then(|v| v.as_str()) {
                for name in names.split_whitespace() {
                    let slot = categories
                        .entry(name.to_owned())
                        .or_insert_with(|| Some(kind.clone()));
                    if slot.as_ref() != Some(&kind) {
                        *slot = None;
                    }
                }
            }
        }
        let media = response::video_metadata_from_file_ext(&row);
        let row: PostRow = serde_json::from_value(row)?;
        Ok(PostFields {
            categories,
            id: row.id,
            tags: row.tag_string,
            preview_url: row.preview_file_url,
            sample_url: row.large_file_url,
            file_url: row.file_url,
            media,
        })
    })
}

#[derive(Deserialize)]
struct TagRow {
    #[serde(default, rename = "category")]
    kind: serde_json::Value,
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
            category: response::category(&row.kind, false),
            name: row.name,
            count: row.post_count,
        }),
        prefix,
        limit,
    )
}
