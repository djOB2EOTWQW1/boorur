use crate::{BookmarkError, posts::*};
use booru_core::{MediaMetadata, Post, PostId, PostTag, Rating, Tag};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BookmarkMetadata {
    tags: Vec<TagRecord>,
    width: Option<u32>,
    height: Option<u32>,
    size_bytes: Option<String>,
    format: Option<String>,
    kind: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TagRecord {
    name: String,
    category: Option<String>,
}

impl From<&Post> for BookmarkMetadata {
    fn from(post: &Post) -> Self {
        Self {
            tags: post
                .tags
                .iter()
                .map(|tag| TagRecord {
                    name: tag.as_str().into(),
                    category: tag.category.as_ref().map(category_name),
                })
                .collect(),
            width: post.media.width,
            height: post.media.height,
            size_bytes: post.media.size_bytes.map(|size| size.to_string()),
            format: post.media.format.as_ref().map(format_name),
            kind: post.media.kind.map(kind_name).map(str::to_owned),
        }
    }
}

impl BookmarkMetadata {
    pub(crate) fn into_post(self, id: PostId, rating: Rating) -> Result<Post, BookmarkError> {
        let mut post = Post::new(id, Vec::new(), rating, None, None);
        post.tags = self
            .tags
            .into_iter()
            .map(|tag| {
                Ok(PostTag {
                    name: Tag::new(&tag.name).map_err(|_| BookmarkError::InvalidData)?,
                    category: tag.category.as_deref().map(parse_category).transpose()?,
                })
            })
            .collect::<Result<_, BookmarkError>>()?;
        post.media = MediaMetadata {
            width: self.width,
            height: self.height,
            size_bytes: self.size_bytes.as_deref().map(parse_number).transpose()?,
            format: self.format.as_deref().map(parse_format).transpose()?,
            kind: self.kind.as_deref().map(parse_kind).transpose()?,
        };
        Ok(post)
    }
}

pub(crate) fn parse_number(value: &str) -> Result<u64, BookmarkError> {
    let number: u64 = value.parse().map_err(|_| BookmarkError::InvalidData)?;
    if number.to_string() != value {
        return Err(BookmarkError::InvalidData);
    }
    Ok(number)
}

use crate::{
    MetadataStore,
    bookmark_media::thumbnail_mime,
    bookmarks::{
        all_folders, all_rules, folder_name, insert_member, insert_post, insert_rule, parse_folder,
        post_key, write_cover,
    },
};
use base64::{Engine, engine::general_purpose::STANDARD};
use booru_core::{BookmarkFolderId, BookmarkRule, MAX_THUMBNAIL_BYTES, SiteId};
use rusqlite::{Connection, params};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs::File,
    io::{BufWriter, Read, Write},
    path::Path,
};

const EXCHANGE_VERSION: u32 = 1;
const MAX_DOCUMENT_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PostKey {
    site: String,
    number: String,
}

impl From<&PostId> for PostKey {
    fn from(id: &PostId) -> Self {
        Self {
            site: id.site.to_string(),
            number: id.number.to_string(),
        }
    }
}

impl PostKey {
    fn id(&self) -> Result<PostId, BookmarkError> {
        post_key(self.site.clone(), parse_number(&self.number)?.to_be_bytes())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExchangePost {
    key: PostKey,
    rating: String,
    metadata: BookmarkMetadata,
    thumbnail: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExchangeFolder {
    id: String,
    parent: Option<String>,
    name: String,
    cover: Option<PostKey>,
    members: Vec<PostKey>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExchangeRule {
    folder: String,
    site: Option<String>,
    tag: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Exchange {
    version: u32,
    posts: Vec<ExchangePost>,
    folders: Vec<ExchangeFolder>,
    rules: Vec<ExchangeRule>,
}

impl MetadataStore {
    /// Export the complete library from a single snapshot. Existing files are protected.
    pub fn export_bookmarks(&mut self, destination: &Path) -> Result<(), BookmarkError> {
        let directory = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        let tx = self.connection.transaction()?;
        let mut out = BufWriter::new(LimitedWriter {
            inner: file.as_file_mut(),
            remaining: MAX_DOCUMENT_BYTES,
        });
        write!(out, "{{\"version\":{EXCHANGE_VERSION},\"posts\":[")?;
        write_posts(&tx, &mut out)?;
        out.write_all(b"],\"folders\":[")?;
        for (index, folder) in all_folders(&tx)?.into_iter().enumerate() {
            if index != 0 {
                out.write_all(b",")?;
            }
            let id = folder.id.to_string();
            let cover = read_cover(&tx, &id)?;
            let mut query = tx.prepare(
                "SELECT site,number FROM bookmark_members WHERE folder=?1 ORDER BY position,site,number"
            )?;
            let mut rows = query.query([&id])?;
            let mut members = Vec::new();
            while let Some(row) = rows.next()? {
                members.push(PostKey::from(&post_key(row.get(0)?, row.get(1)?)?));
            }
            serde_json::to_writer(
                &mut out,
                &ExchangeFolder {
                    id,
                    parent: folder.parent.map(|id| id.to_string()),
                    name: folder.name,
                    cover,
                    members,
                },
            )?;
        }
        out.write_all(b"],\"rules\":")?;
        let rules: Vec<_> = all_rules(&tx)?
            .into_iter()
            .map(|rule| ExchangeRule {
                folder: rule.folder.to_string(),
                site: rule.site.map(|site| site.to_string()),
                tag: rule.tag.as_str().into(),
            })
            .collect();
        serde_json::to_writer(&mut out, &rules)?;
        out.write_all(b"}")?;
        out.flush()?;
        drop(out);
        tx.commit()?;
        file.as_file().sync_all()?;
        file.persist_noclobber(destination)
            .map_err(|error| error.error)?;
        Ok(())
    }

    /// Merge a versioned exchange, preserving already stored posts and folders.
    pub fn import_bookmarks(&mut self, source: &Path) -> Result<(), BookmarkError> {
        let input = File::open(source)?;
        if !input.metadata()?.is_file() || input.metadata()?.len() > MAX_DOCUMENT_BYTES {
            return Err(BookmarkError::InvalidData);
        }
        let mut bytes = Vec::new();
        input.take(MAX_DOCUMENT_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_DOCUMENT_BYTES {
            return Err(BookmarkError::InvalidData);
        }
        let exchange: Exchange = serde_json::from_slice(&bytes)?;
        drop(bytes);
        if exchange.version != EXCHANGE_VERSION {
            return Err(BookmarkError::Version(exchange.version));
        }
        let order = folder_order(&exchange.folders)?;
        let tx = self.bookmark_write()?;
        let mut posts = HashSet::new();
        for entry in exchange.posts {
            let id = entry.key.id()?;
            if !posts.insert(id.clone()) {
                return Err(BookmarkError::InvalidData);
            }
            let post = entry.metadata.into_post(id, parse_rating(&entry.rating)?)?;
            let thumbnail = entry
                .thumbnail
                .as_deref()
                .map(decode_thumbnail)
                .transpose()?;
            // Media in an exchange cannot replace or attach to a preexisting snapshot.
            if insert_post(&tx, &post, None)? {
                if let Some(bytes) = thumbnail {
                    tx.execute(
                        "INSERT INTO bookmark_media(site,number,bytes) VALUES(?1,?2,?3)",
                        (post.id.site.as_str(), post.id.number.to_be_bytes(), bytes),
                    )?;
                }
            }
        }
        for folder in order {
            let is_new = tx.execute(
                "INSERT INTO bookmark_folders(id,parent,name,position)
                 VALUES(?1,?2,?3,(SELECT COALESCE(MAX(position)+1,0) FROM bookmark_folders WHERE parent IS ?2))
                 ON CONFLICT(id) DO NOTHING", params![folder.id, folder.parent, folder.name],
            )? == 1;
            let mut members = HashSet::new();
            for member in &folder.members {
                let id = member.id()?;
                if !posts.contains(&id) || !members.insert(id.clone()) {
                    return Err(BookmarkError::InvalidData);
                }
                insert_member(&tx, &folder.id, &id)?;
            }
            if let Some(cover) = &folder.cover {
                let id = cover.id()?;
                if !members.contains(&id) {
                    return Err(BookmarkError::InvalidData);
                }
                if is_new {
                    write_cover(&tx, &folder.id, Some(&id))?;
                }
            }
        }
        let folder_ids: HashSet<_> = exchange
            .folders
            .iter()
            .map(|folder| folder.id.as_str())
            .collect();
        for rule in exchange.rules {
            if !folder_ids.contains(rule.folder.as_str()) {
                return Err(BookmarkError::InvalidData);
            }
            insert_rule(
                &tx,
                &BookmarkRule {
                    folder: parse_folder(&rule.folder)?,
                    site: rule
                        .site
                        .as_deref()
                        .map(SiteId::new)
                        .transpose()
                        .map_err(|_| BookmarkError::InvalidData)?,
                    tag: Tag::new(&rule.tag).map_err(|_| BookmarkError::InvalidData)?,
                },
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

fn read_cover(conn: &Connection, folder: &str) -> Result<Option<PostKey>, BookmarkError> {
    let (site, number) = conn.query_row(
        "SELECT cover_site,cover_number FROM bookmark_folders WHERE id=?1",
        [folder],
        |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, Option<[u8; 8]>>(1)?,
            ))
        },
    )?;
    site.zip(number)
        .map(|(site, number)| post_key(site, number).map(|id| PostKey::from(&id)))
        .transpose()
}

fn write_posts(conn: &Connection, out: &mut impl Write) -> Result<(), BookmarkError> {
    let mut query = conn.prepare(
        "SELECT p.site,p.number,p.rating,p.metadata,m.bytes FROM bookmark_posts p
         LEFT JOIN bookmark_media m USING(site,number) ORDER BY p.position,p.site,p.number",
    )?;
    let mut rows = query.query([])?;
    let mut first = true;
    while let Some(row) = rows.next()? {
        if !first {
            out.write_all(b",")?;
        }
        first = false;
        let id = post_key(row.get(0)?, row.get(1)?)?;
        let thumbnail: Option<Vec<u8>> = row.get(4)?;
        serde_json::to_writer(
            &mut *out,
            &ExchangePost {
                key: PostKey::from(&id),
                rating: row.get(2)?,
                metadata: serde_json::from_str(&row.get::<_, String>(3)?)?,
                thumbnail: thumbnail.map(|bytes| STANDARD.encode(bytes)),
            },
        )?;
    }
    Ok(())
}

fn decode_thumbnail(encoded: &str) -> Result<Vec<u8>, BookmarkError> {
    if encoded.len() > MAX_THUMBNAIL_BYTES.div_ceil(3) * 4 {
        return Err(BookmarkError::InvalidThumbnail);
    }
    let bytes = STANDARD
        .decode(encoded)
        .map_err(|_| BookmarkError::InvalidThumbnail)?;
    thumbnail_mime(&bytes)?;
    Ok(bytes)
}

fn folder_order(folders: &[ExchangeFolder]) -> Result<Vec<&ExchangeFolder>, BookmarkError> {
    let mut ids = HashSet::new();
    let mut children: HashMap<Option<BookmarkFolderId>, Vec<&ExchangeFolder>> = HashMap::new();
    for folder in folders {
        let id = parse_folder(&folder.id)?;
        if !ids.insert(id) || folder_name(&folder.name)? != folder.name {
            return Err(BookmarkError::InvalidData);
        }
        let parent = folder.parent.as_deref().map(parse_folder).transpose()?;
        children.entry(parent).or_default().push(folder);
    }
    let mut queue = VecDeque::from(children.remove(&None).unwrap_or_default());
    let mut order = Vec::with_capacity(folders.len());
    while let Some(folder) = queue.pop_front() {
        order.push(folder);
        if let Some(branch) = children.remove(&Some(parse_folder(&folder.id)?)) {
            queue.extend(branch);
        }
    }
    if order.len() != folders.len() {
        return Err(BookmarkError::InvalidData);
    }
    Ok(order)
}

struct LimitedWriter<W> {
    inner: W,
    remaining: u64,
}

impl<W: Write> Write for LimitedWriter<W> {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        if buffer.len() as u64 > self.remaining {
            return Err(std::io::Error::other(
                "bookmark exchange exceeds size limit",
            ));
        }
        let written = self.inner.write(buffer)?;
        self.remaining -= written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}
