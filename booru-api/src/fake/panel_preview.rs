use booru_core::{PageRequest, PostPage, ProviderError, SiteId};
use serde_json::json;

/// Synthetic provider responses shared by the bridge test and the graphical stand.
pub fn panel_preview_posts(site: &SiteId, page: PageRequest) -> Result<PostPage, ProviderError> {
    if page.number.get() > 1 {
        return Ok(PostPage::default());
    }
    let name = site.as_str();
    let gelbooru = name == "gelbooru";
    let danbooru = name == "danbooru";
    let yandere = name == "yande.re";
    let rows = (1..=10)
        .filter(|id| !yandere || !matches!(id, 7 | 8))
        .map(|id| {
            let extension = match id {
                7 => "webm",
                8 => "mp4",
                _ => "png",
            };
            let original =
                format!("https://img4.gelbooru.com/panel-fixture/original/{id}.{extension}");
            let preview = (id != 6)
                .then(|| format!("https://img4.gelbooru.com/panel-fixture/thumbnail/{id}.webp"));
            let sample = match id {
                2 if !gelbooru => None,
                6 => None,
                9 => Some(original.clone()),
                _ => Some(format!(
                    "https://img4.gelbooru.com/panel-fixture/sample/{id}.webp"
                )),
            };
            let mut row = json!({
                "id": id, "rating": if gelbooru { "general" } else if yandere { "s" } else { "g" },
                "file_url": (!matches!(id, 3 | 6)).then_some(original)
            });
            row[if danbooru { "tag_string" } else { "tags" }] = json!("panelquality");
            row[if danbooru {
                "preview_file_url"
            } else {
                "preview_url"
            }] = json!(preview);
            row[if danbooru {
                "large_file_url"
            } else {
                "sample_url"
            }] = json!(sample);
            if gelbooru {
                row["sample"] = json!(u8::from(id != 2));
                row["image"] = json!(format!("{id}.{extension}"));
            } else {
                row["file_ext"] = json!(extension);
            }
            row
        })
        .collect::<Vec<_>>();
    let bytes = if gelbooru {
        json!({ "@attributes": {"count": rows.len(), "offset": 0}, "post": rows }).to_string()
    } else {
        json!(rows).to_string()
    };
    match name {
        "danbooru" => crate::danbooru::response::posts(site, bytes.as_bytes(), page.size),
        "gelbooru" => crate::gelbooru::response::posts(site, bytes.as_bytes(), page),
        "yande.re" => crate::yandere::response::posts(site, bytes.as_bytes(), page.size),
        _ => unreachable!("fixture is only registered for supported sites"),
    }
}
