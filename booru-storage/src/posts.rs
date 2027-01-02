use crate::{MetadataStore, StorageError};
use booru_core::{
    MediaFormat, MediaKind, MediaMetadata, Post, PostId, PostTag, Rating, Tag, TagCategory,
};
use rusqlite::params;

impl MetadataStore {
    /// Insert a post or atomically replace all metadata for its site and number.
    pub fn save_post(&mut self, post: &Post) -> Result<(), StorageError> {
        let tx = self.connection.transaction()?;
        write_post(&tx, post)?;
        tx.commit()?;
        Ok(())
    }

    /// Read the post and its ordered tags from one database snapshot.
    pub fn get_post(&mut self, id: &PostId) -> Result<Option<Post>, StorageError> {
        let tx = self.connection.transaction()?;
        read_post(&tx, id)
    }
}

pub(crate) fn write_post(tx: &rusqlite::Connection, post: &Post) -> Result<(), StorageError> {
    let site = post.id.site.as_str();
    let number = post.id.number.to_be_bytes();
    tx.execute(
        "INSERT INTO posts (site, number, rating, preview_url, original_url,
                                width, height, size_bytes, format, media_kind)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT (site, number) DO UPDATE SET
                 rating = excluded.rating,
                 preview_url = excluded.preview_url,
                 original_url = excluded.original_url,
                 width = excluded.width, height = excluded.height,
                 size_bytes = excluded.size_bytes, format = excluded.format,
                 media_kind = excluded.media_kind",
        params![
            site,
            number,
            rating_name(post.rating),
            post.preview_url(),
            post.download_url().ok(),
            post.media.width,
            post.media.height,
            post.media.size_bytes.map(u64::to_be_bytes),
            post.media.format.as_ref().map(format_name),
            post.media.kind.map(kind_name)
        ],
    )?;
    tx.execute(
        "DELETE FROM post_tags WHERE site = ?1 AND number = ?2",
        (site, number),
    )?;
    {
        let mut insert = tx.prepare(
                "INSERT INTO post_tags (site, number, position, tag, category) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
        for (position, tag) in (0_i64..).zip(&post.tags) {
            insert.execute((
                site,
                number,
                position,
                tag.as_str(),
                tag.category.as_ref().map(category_name),
            ))?;
        }
    }
    Ok(())
}

pub(crate) fn read_post(
    tx: &rusqlite::Connection,
    id: &PostId,
) -> Result<Option<Post>, StorageError> {
    let key = (id.site.as_str(), id.number.to_be_bytes());
    let mut query = tx.prepare(
        "SELECT rating, preview_url, original_url, width, height, size_bytes, format, media_kind
             FROM posts WHERE site = ?1 AND number = ?2",
    )?;
    let mut rows = query.query(key)?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let rating = parse_rating(&row.get::<_, String>(0)?)?;
    let mut post = Post::new(id.clone(), Vec::new(), rating, row.get(1)?, row.get(2)?);
    let size: Option<[u8; 8]> = row.get(5)?;
    let format: Option<String> = row.get(6)?;
    let kind: Option<String> = row.get(7)?;
    post.media = MediaMetadata {
        width: row.get(3)?,
        height: row.get(4)?,
        size_bytes: size.map(u64::from_be_bytes),
        format: format.as_deref().map(parse_format).transpose()?,
        kind: kind.as_deref().map(parse_kind).transpose()?,
    };
    let mut query = tx.prepare(
        "SELECT tag, category FROM post_tags WHERE site = ?1 AND number = ?2 ORDER BY position",
    )?;
    let mut rows = query.query(key)?;
    while let Some(row) = rows.next()? {
        let tag: String = row.get(0)?;
        let category: Option<String> = row.get(1)?;
        post.tags.push(PostTag {
            name: Tag::new(&tag)?,
            category: category.as_deref().map(parse_category).transpose()?,
        });
    }
    Ok(Some(post))
}

pub(crate) fn rating_name(rating: Rating) -> &'static str {
    match rating {
        Rating::Safe => "safe",
        Rating::General => "general",
        Rating::Sensitive => "sensitive",
        Rating::Questionable => "questionable",
        Rating::Explicit => "explicit",
    }
}

pub(crate) fn parse_rating(name: &str) -> Result<Rating, StorageError> {
    match name {
        "safe" => Ok(Rating::Safe),
        "general" => Ok(Rating::General),
        "sensitive" => Ok(Rating::Sensitive),
        "questionable" => Ok(Rating::Questionable),
        "explicit" => Ok(Rating::Explicit),
        _ => Err(StorageError::InvalidRating(name.to_owned())),
    }
}

pub(crate) fn kind_name(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Image => "image",
        MediaKind::Animation => "animation",
        MediaKind::Video => "video",
    }
}

pub(crate) fn parse_kind(kind: &str) -> Result<MediaKind, StorageError> {
    match kind {
        "image" => Ok(MediaKind::Image),
        "animation" => Ok(MediaKind::Animation),
        "video" => Ok(MediaKind::Video),
        _ => Err(StorageError::InvalidMetadata),
    }
}

// Prefix raw site codes so that e.g. Other("general") cannot become General.
pub(crate) fn category_name(category: &TagCategory) -> String {
    match category {
        TagCategory::Artist => "artist".into(),
        TagCategory::Character => "character".into(),
        TagCategory::Copyright => "copyright".into(),
        TagCategory::General => "general".into(),
        TagCategory::Meta => "meta".into(),
        TagCategory::Other(code) => format!("other:{code}"),
    }
}

pub(crate) fn parse_category(value: &str) -> Result<TagCategory, StorageError> {
    Ok(match value {
        "artist" => TagCategory::Artist,
        "character" => TagCategory::Character,
        "copyright" => TagCategory::Copyright,
        "general" => TagCategory::General,
        "meta" => TagCategory::Meta,
        _ => TagCategory::Other(
            value
                .strip_prefix("other:")
                .ok_or(StorageError::InvalidMetadata)?
                .into(),
        ),
    })
}

pub(crate) fn format_name(format: &MediaFormat) -> String {
    match format {
        MediaFormat::Jpeg => "jpeg".into(),
        MediaFormat::Png => "png".into(),
        MediaFormat::Gif => "gif".into(),
        MediaFormat::WebP => "webp".into(),
        MediaFormat::WebM => "webm".into(),
        MediaFormat::Mp4 => "mp4".into(),
        MediaFormat::Other(code) => format!("other:{code}"),
    }
}

pub(crate) fn parse_format(value: &str) -> Result<MediaFormat, StorageError> {
    Ok(match value {
        "jpeg" => MediaFormat::Jpeg,
        "png" => MediaFormat::Png,
        "gif" => MediaFormat::Gif,
        "webp" => MediaFormat::WebP,
        "webm" => MediaFormat::WebM,
        "mp4" => MediaFormat::Mp4,
        _ => MediaFormat::Other(
            value
                .strip_prefix("other:")
                .ok_or(StorageError::InvalidMetadata)?
                .into(),
        ),
    })
}
