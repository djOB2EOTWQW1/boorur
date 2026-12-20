use crate::{BookmarkError, MetadataStore, posts::parse_rating};
use booru_core::{BookmarkFolderId, MAX_THUMBNAIL_BYTES, PostId, RatingSelection, SiteId};
use rusqlite::Params;

#[derive(Debug, PartialEq, Eq)]
pub struct BookmarkThumbnail {
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

pub(crate) fn thumbnail_mime(bytes: &[u8]) -> Result<&'static str, BookmarkError> {
    if bytes.is_empty() || bytes.len() > MAX_THUMBNAIL_BYTES {
        return Err(BookmarkError::InvalidThumbnail);
    }
    infer::get(bytes)
        .map(|kind| kind.mime_type())
        .filter(|mime| {
            matches!(
                *mime,
                "image/jpeg" | "image/png" | "image/gif" | "image/webp"
            )
        })
        .ok_or(BookmarkError::InvalidThumbnail)
}

impl MetadataStore {
    pub fn bookmark_thumbnail(
        &self,
        id: &PostId,
        ratings: impl Fn(&SiteId) -> RatingSelection,
    ) -> Result<Option<BookmarkThumbnail>, BookmarkError> {
        self.read_bookmark_media(
            "SELECT p.site, p.rating, m.bytes FROM bookmark_posts p
             JOIN bookmark_media m USING(site, number) WHERE p.site=?1 AND p.number=?2",
            (id.site.as_str(), id.number.to_be_bytes()),
            ratings,
        )
    }

    pub fn bookmark_cover(
        &self,
        folder: BookmarkFolderId,
        ratings: impl Fn(&SiteId) -> RatingSelection,
    ) -> Result<Option<BookmarkThumbnail>, BookmarkError> {
        self.read_bookmark_media(
            "SELECT p.site, p.rating, m.bytes FROM bookmark_folders f
             JOIN bookmark_posts p ON p.site=f.cover_site AND p.number=f.cover_number
             JOIN bookmark_media m ON m.site=p.site AND m.number=p.number WHERE f.id=?1",
            [folder.to_string()],
            ratings,
        )
    }

    fn read_bookmark_media(
        &self,
        sql: &str,
        params: impl Params,
        ratings: impl Fn(&SiteId) -> RatingSelection,
    ) -> Result<Option<BookmarkThumbnail>, BookmarkError> {
        let mut query = self.connection.prepare(sql)?;
        let mut rows = query.query(params)?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        let site = SiteId::new(row.get::<_, String>(0)?.as_str())
            .map_err(|_| BookmarkError::InvalidData)?;
        if !ratings(&site).allows(parse_rating(&row.get::<_, String>(1)?)?) {
            return Ok(None);
        }
        let bytes: Vec<u8> = row.get(2)?;
        Ok(Some(BookmarkThumbnail {
            mime: thumbnail_mime(&bytes)?,
            bytes,
        }))
    }
}

pub(crate) fn write_thumbnail(
    conn: &rusqlite::Connection,
    id: &PostId,
    bytes: &[u8],
) -> Result<(), BookmarkError> {
    thumbnail_mime(bytes)?;
    conn.execute(
        "INSERT INTO bookmark_media(site,number,bytes) VALUES(?1,?2,?3)
         ON CONFLICT(site,number) DO UPDATE SET bytes=excluded.bytes",
        (id.site.as_str(), id.number.to_be_bytes(), bytes),
    )?;
    Ok(())
}
