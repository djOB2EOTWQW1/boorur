use crate::{MetadataStore, StorageError};
use booru_core::{Post, PostId, Rating, Tag};
use rusqlite::{OptionalExtension, params};

impl MetadataStore {
    /// Insert a post or atomically replace all metadata for its site and number.
    pub fn save_post(&mut self, post: &Post) -> Result<(), StorageError> {
        let tx = self.connection.transaction()?;
        let site = post.id.site.as_str();
        let number = post.id.number.to_be_bytes();
        tx.execute(
            "INSERT INTO posts (site, number, rating, preview_url, original_url)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (site, number) DO UPDATE SET
                 rating = excluded.rating,
                 preview_url = excluded.preview_url,
                 original_url = excluded.original_url",
            params![
                site,
                number,
                rating_name(post.rating),
                post.preview_url(),
                post.download_url().ok()
            ],
        )?;
        tx.execute(
            "DELETE FROM post_tags WHERE site = ?1 AND number = ?2",
            (site, number),
        )?;
        {
            let mut insert = tx.prepare(
                "INSERT INTO post_tags (site, number, position, tag) VALUES (?1, ?2, ?3, ?4)",
            )?;
            for (position, tag) in (0_i64..).zip(&post.tags) {
                insert.execute((site, number, position, tag.as_str()))?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Read the post and its ordered tags from one database snapshot.
    pub fn get_post(&mut self, id: &PostId) -> Result<Option<Post>, StorageError> {
        let tx = self.connection.transaction()?;
        let key = (id.site.as_str(), id.number.to_be_bytes());
        let fields = tx.query_row(
            "SELECT rating, preview_url, original_url FROM posts WHERE site = ?1 AND number = ?2",
            key,
            |row| Ok((row.get::<_, String>(0)?, row.get(1)?, row.get(2)?)),
        ).optional()?;
        let Some((name, preview_url, original_url)) = fields else {
            return Ok(None);
        };
        let rating = parse_rating(&name)?;
        let mut query = tx.prepare(
            "SELECT tag FROM post_tags WHERE site = ?1 AND number = ?2 ORDER BY position",
        )?;
        let mut rows = query.query(key)?;
        let mut tags = Vec::new();
        while let Some(row) = rows.next()? {
            let tag: String = row.get(0)?;
            tags.push(Tag::new(&tag)?);
        }
        Ok(Some(Post::new(
            id.clone(),
            tags,
            rating,
            preview_url,
            original_url,
        )))
    }
}

fn rating_name(rating: Rating) -> &'static str {
    match rating {
        Rating::Safe => "safe",
        Rating::General => "general",
        Rating::Sensitive => "sensitive",
        Rating::Questionable => "questionable",
        Rating::Explicit => "explicit",
    }
}

fn parse_rating(name: &str) -> Result<Rating, StorageError> {
    match name {
        "safe" => Ok(Rating::Safe),
        "general" => Ok(Rating::General),
        "sensitive" => Ok(Rating::Sensitive),
        "questionable" => Ok(Rating::Questionable),
        "explicit" => Ok(Rating::Explicit),
        _ => Err(StorageError::InvalidRating(name.to_owned())),
    }
}
