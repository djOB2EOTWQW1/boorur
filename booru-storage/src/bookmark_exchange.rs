use crate::{BookmarkError, posts::*};
use booru_core::{MediaMetadata, Post, PostId, PostTag, Rating, Tag};
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{DeserializeSeed, Error as _, MapAccess, SeqAccess, Visitor},
};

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
    bookmark_media::{thumbnail_mime, write_thumbnail},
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
    io::{BufReader, BufWriter, Write},
    path::Path,
};

const EXCHANGE_VERSION: u32 = 1;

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

impl MetadataStore {
    /// Export the complete library from a single snapshot. Existing files are protected.
    pub fn export_bookmarks(&mut self, destination: &Path) -> Result<(), BookmarkError> {
        let directory = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        let tx = self.connection.transaction()?;
        let mut out = BufWriter::new(file.as_file_mut());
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
        if !std::fs::metadata(source)?.is_file() {
            return Err(BookmarkError::InvalidData);
        }
        let input = File::open(source)?;
        let tx = self.bookmark_write()?;
        let mut reader = ExchangeReader {
            connection: &tx,
            post_ids: HashSet::new(),
            error: None,
        };
        let mut json = serde_json::Deserializer::from_reader(BufReader::new(input));
        let (folders, rules) = match json.deserialize_map(&mut reader) {
            Ok(rest) => rest,
            Err(error) => return Err(reader.error.unwrap_or(BookmarkError::Json(error))),
        };
        json.end()?;
        let order = folder_order(&folders)?;
        for folder in order {
            let is_new = tx.execute(
                "INSERT INTO bookmark_folders(id,parent,name,position,auto_add)
                 VALUES(?1,?2,?3,(SELECT COALESCE(MAX(position)+1,0) FROM bookmark_folders WHERE parent IS ?2),1)
                 ON CONFLICT(id) DO NOTHING", params![folder.id, folder.parent, folder.name],
            )? == 1;
            let mut members = HashSet::new();
            for member in &folder.members {
                let id = member.id()?;
                if !reader.post_ids.contains(&id) || !members.insert(id.clone()) {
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
        let folder_ids: HashSet<_> = folders.iter().map(|folder| folder.id.as_str()).collect();
        for rule in rules {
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

// A portable library can be larger than RAM. Deserialize and persist one post
// at a time, keeping only identities and folder metadata for reference validation.
struct ExchangeReader<'a> {
    connection: &'a Connection,
    post_ids: HashSet<PostId>,
    error: Option<BookmarkError>,
}

impl ExchangeReader<'_> {
    fn insert(&mut self, entry: ExchangePost) -> Result<(), BookmarkError> {
        let id = entry.key.id()?;
        if !self.post_ids.insert(id.clone()) {
            return Err(BookmarkError::InvalidData);
        }
        let post = entry.metadata.into_post(id, parse_rating(&entry.rating)?)?;
        let thumbnail = entry
            .thumbnail
            .as_deref()
            .map(decode_thumbnail)
            .transpose()?;
        // Imported media cannot attach to or replace a local snapshot.
        if insert_post(self.connection, &post)?
            && let Some(bytes) = thumbnail
        {
            write_thumbnail(self.connection, &post.id, &bytes)?;
        }
        Ok(())
    }
}

impl<'de> Visitor<'de> for &mut ExchangeReader<'_> {
    type Value = (Vec<ExchangeFolder>, Vec<ExchangeRule>);

    fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("a versioned bookmark exchange object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let (mut version, mut posts, mut folders, mut rules) = (false, false, None, None);
        while let Some(field) = map.next_key::<String>()? {
            match field.as_str() {
                "version" if !version => {
                    let actual = map.next_value::<u32>()?;
                    if actual != EXCHANGE_VERSION {
                        self.error = Some(BookmarkError::Version(actual));
                        return Err(A::Error::custom("unsupported bookmark exchange version"));
                    }
                    version = true;
                }
                "posts" if !posts => {
                    map.next_value_seed(ReadPosts(self))?;
                    posts = true;
                }
                "folders" if folders.is_none() => folders = Some(map.next_value()?),
                "rules" if rules.is_none() => rules = Some(map.next_value()?),
                "version" | "posts" | "folders" | "rules" => {
                    return Err(A::Error::custom("duplicate bookmark exchange field"));
                }
                _ => {
                    return Err(A::Error::unknown_field(
                        &field,
                        &["version", "posts", "folders", "rules"],
                    ));
                }
            }
        }
        if !version {
            return Err(A::Error::missing_field("version"));
        }
        if !posts {
            return Err(A::Error::missing_field("posts"));
        }
        Ok((
            folders.ok_or_else(|| A::Error::missing_field("folders"))?,
            rules.ok_or_else(|| A::Error::missing_field("rules"))?,
        ))
    }
}

struct ReadPosts<'a, 'db>(&'a mut ExchangeReader<'db>);

impl<'de> DeserializeSeed<'de> for ReadPosts<'_, '_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, json: D) -> Result<(), D::Error> {
        json.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for ReadPosts<'_, '_> {
    type Value = ();

    fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("an array of bookmark posts")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<(), A::Error> {
        while let Some(post) = sequence.next_element::<ExchangePost>()? {
            if let Err(error) = self.0.insert(post) {
                self.0.error = Some(error);
                return Err(A::Error::custom("invalid bookmark post"));
            }
        }
        Ok(())
    }
}
