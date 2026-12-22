//! Anonymous temporary files for unloaded feeds. Only an explicit RestoreSession
//! preference creates a named, atomically replaced startup document.
use crate::{AppPaths, Startup, posts::*};
use booru_core::*;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Seek, Write},
    num::NonZeroU32,
    sync::{Arc, Mutex},
};

const VERSION: u32 = 1;
#[derive(Serialize, Deserialize)]
struct Document {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active: Option<usize>,
    version: u32,
    tabs: Vec<serde_json::Value>,
}
#[derive(Serialize, Deserialize)]
struct Draft {
    site: String,
    tags: Vec<String>,
    ratings: Option<Vec<String>>,
    feed: Option<serde_json::Value>,
}
#[derive(Serialize, Deserialize)]
struct Image {
    version: u32,
    site: String,
    posts: Vec<Record>,
    next: Option<(NonZeroU32, NonZeroU32)>,
    selected: Option<u64>,
    anchor: Option<u64>,
    offset: i64,
    panel_open: bool,
    pinned: bool,
    panel_width: Option<u32>,
    #[serde(default)]
    layout: u8,
    #[serde(default)]
    card_size: Option<u32>,
    #[serde(default)]
    wrap_tags: bool,
    #[serde(default)]
    image_collapsed: bool,
    #[serde(default)]
    info_collapsed: bool,
    image_height: Option<u32>,
    temporary: bool,
}
#[derive(Serialize, Deserialize)]
struct Record {
    number: u64,
    rating: String,
    tags: Vec<(String, Option<String>)>,
    preview: Option<String>,
    sample: Option<String>,
    original: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    size: Option<u64>,
    format: Option<String>,
    kind: Option<String>,
}
impl From<&Post> for Record {
    fn from(p: &Post) -> Self {
        Self {
            number: p.id.number,
            rating: rating_name(p.rating).into(),
            tags: p
                .tags
                .iter()
                .map(|t| (t.as_str().into(), t.category.as_ref().map(category_name)))
                .collect(),
            preview: p.preview_url().map(String::from),
            sample: p.sample_url().map(String::from),
            original: p.download_url().ok().map(String::from),
            width: p.media.width,
            height: p.media.height,
            size: p.media.size_bytes,
            format: p.media.format.as_ref().map(format_name),
            kind: p.media.kind.map(kind_name).map(String::from),
        }
    }
}
impl Record {
    fn decode(self, site: &SiteId) -> Option<Post> {
        let mut p = Post::new(
            PostId {
                site: site.clone(),
                number: self.number,
            },
            vec![],
            parse_rating(&self.rating).ok()?,
            self.preview,
            self.original,
        )
        .with_sample(self.sample);
        for (name, category) in self.tags {
            p.tags.push(PostTag {
                name: Tag::new(&name).ok()?,
                category: category.as_deref().map(parse_category).transpose().ok()?,
            });
        }
        p.media = MediaMetadata {
            width: self.width,
            height: self.height,
            size_bytes: self.size,
            format: self.format.as_deref().map(parse_format).transpose().ok()?,
            kind: self.kind.as_deref().map(parse_kind).transpose().ok()?,
        };
        Some(p)
    }
}
impl Image {
    fn encode(site: &SiteId, f: &FeedImage) -> Self {
        let v = &f.view;
        Self {
            version: VERSION,
            site: site.as_str().into(),
            posts: f.posts.iter().map(Record::from).collect(),
            next: f.next.map(|p| (p.number, p.size)),
            selected: f.selected.as_ref().map(|p| p.number),
            anchor: v.anchor.as_ref().map(|p| p.number),
            offset: v.offset,
            panel_open: v.panel_open,
            pinned: v.pinned,
            panel_width: v.panel_width,
            layout: v.layout,
            card_size: v.card_size,
            wrap_tags: v.wrap_tags,
            image_collapsed: v.image_collapsed,
            info_collapsed: v.info_collapsed,
            image_height: v.image_height,
            temporary: f.temporary,
        }
    }
    fn decode(self, site: &SiteId) -> Option<FeedImage> {
        if self.version != VERSION || self.site != site.as_str() {
            return None;
        }
        let id = |number| PostId {
            site: site.clone(),
            number,
        };
        Some(FeedImage {
            posts: self
                .posts
                .into_iter()
                .map(|p| p.decode(site))
                .collect::<Option<_>>()?,
            next: self.next.map(|(number, size)| PageRequest { number, size }),
            selected: self.selected.map(id),
            temporary: self.temporary,
            view: TabView {
                anchor: self.anchor.map(id),
                offset: self.offset,
                panel_open: self.panel_open,
                pinned: self.pinned,
                panel_width: self.panel_width,
                layout: self.layout,
                card_size: self.card_size,
                wrap_tags: self.wrap_tags,
                image_collapsed: self.image_collapsed,
                info_collapsed: self.info_collapsed,
                image_height: self.image_height,
            },
        })
    }
}
fn ratings(r: &RatingSelection) -> Option<Vec<String>> {
    match r {
        RatingSelection::Default => None,
        RatingSelection::Explicit(set) => {
            Some(set.iter().map(|r| rating_name(*r).to_owned()).collect())
        }
    }
}

struct TempFeed {
    bytes: u64,
    site: SiteId,
    file: Mutex<fs::File>,
}
impl SavedFeed for TempFeed {
    fn stored_bytes(&self) -> u64 {
        self.bytes
    }
    fn read(&self) -> Option<FeedImage> {
        let mut file = self.file.lock().ok()?;
        file.rewind().ok()?;
        serde_json::from_reader::<_, Image>(&mut *file)
            .ok()?
            .decode(&self.site)
    }
}
pub struct SessionState(AppPaths, bool);
impl SessionState {
    pub fn new(paths: &AppPaths) -> Self {
        Self(paths.clone(), false)
    }

    pub fn keep_reveal(&mut self, keep: bool) {
        self.1 = keep;
    }
    pub fn unload(&self, app: &mut AppFacade, id: SessionId) -> io::Result<bool> {
        let Some(draft) = app.session_draft(id) else {
            return Ok(false);
        };
        app.unload_session(id, |feed| {
            fs::create_dir_all(self.0.cache_dir())?;
            let mut file = tempfile::tempfile_in(self.0.cache_dir())?;
            let mut writer = io::BufWriter::new(&mut file);
            serde_json::to_writer(&mut writer, &Image::encode(&draft.site, feed))?;
            writer.flush()?;
            drop(writer);
            Ok(Arc::new(TempFeed {
                bytes: file.metadata()?.len(),
                site: draft.site,
                file: Mutex::new(file),
            }))
        })
    }

    pub fn save(&self, app: &AppFacade, order: &[SessionId], mode: Startup) -> io::Result<()> {
        self.save_active(app, order, mode, None)
    }
    pub fn save_active(
        &self,
        app: &AppFacade,
        order: &[SessionId],
        mode: Startup,
        current: Option<SessionId>,
    ) -> io::Result<()> {
        let mut active = None;
        let path = self.0.session_file();
        let mut tabs = Vec::new();
        if mode == Startup::RestoreSession {
            for &id in order {
                let Some(t) = app.startup_snapshot(id, self.1) else {
                    continue;
                };
                if Some(id) == current {
                    active = Some(tabs.len());
                }
                let d = t.draft;
                tabs.push(serde_json::to_value(Draft {
                    site: d.site.as_str().into(),
                    tags: d.query.tags.iter().map(|t| t.as_str().to_owned()).collect(),
                    ratings: ratings(&d.query.ratings),
                    feed: t
                        .feed
                        .map(|f| serde_json::to_value(Image::encode(&d.site, &f)))
                        .transpose()?,
                })?);
            }
        }
        if tabs.is_empty() {
            return match fs::remove_file(path) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                r => r,
            };
        }
        fs::create_dir_all(self.0.data_dir())?;
        let mut file = tempfile::NamedTempFile::new_in(self.0.data_dir())?;
        serde_json::to_writer(
            &mut file,
            &Document {
                active,
                version: VERSION,
                tabs,
            },
        )?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }

    /// The resolver returns None for unsupported sites. Invalid payloads degrade to
    /// validated drafts without a provider, media requests or implicit searches.
    pub fn restore(
        &self,
        app: &mut AppFacade,
        mode: Startup,
        resolve: impl Fn(&SiteId) -> Option<RatingSelection>,
    ) -> io::Result<Vec<SessionId>> {
        self.restore_active(app, mode, resolve).map(|p| p.0)
    }
    pub fn restore_active(
        &self,
        app: &mut AppFacade,
        mode: Startup,
        resolve: impl Fn(&SiteId) -> Option<RatingSelection>,
    ) -> io::Result<(Vec<SessionId>, Option<SessionId>)> {
        if mode != Startup::RestoreSession {
            return Ok((vec![], None));
        }
        let file = match fs::File::open(self.0.session_file()) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((vec![], None)),
            v => v?,
        };
        let doc: Document = serde_json::from_reader(io::BufReader::new(file))
            .map_err(|_| io::ErrorKind::InvalidData)?;
        if doc.version != VERSION {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut active = None;
        let ids = doc
            .tabs
            .into_iter()
            .enumerate()
            .filter_map(|(i, v)| {
                let d: Draft = serde_json::from_value(v).ok()?;
                let site = SiteId::new(&d.site).ok()?;
                let current = resolve(&site)?;
                let tags = d
                    .tags
                    .iter()
                    .map(|s| Tag::new(s))
                    .collect::<Result<_, _>>()
                    .ok()?;
                let feed = d
                    .feed
                    .filter(|_| d.ratings == ratings(&current))
                    .and_then(|v| serde_json::from_value::<Image>(v).ok()?.decode(&site))
                    .map(|mut f| {
                        f.temporary &= self.1;
                        f
                    });
                let id = app.restore_snapshot(
                    OrdinaryTab {
                        draft: SessionDraft {
                            site,
                            query: SearchQuery {
                                tags,
                                ratings: current,
                            },
                        },
                        feed,
                    },
                    self.1,
                );
                if Some(i) == doc.active {
                    active = Some(id);
                }
                Some(id)
            })
            .collect();
        Ok((ids, active))
    }
}

impl SessionState {
    pub fn close(&self, app: &mut AppFacade, id: SessionId, limit: usize) -> io::Result<bool> {
        if limit > 0 && app.privacy(id) == Some(Privacy::Normal) {
            self.unload(app, id)?;
        }
        Ok(app.close_detached(id, limit))
    }
    /// Returns true if only the query fits.
    pub fn close_bounded(
        &self,
        app: &mut AppFacade,
        id: SessionId,
        limit: usize,
        budget: u64,
    ) -> io::Result<bool> {
        if !self.close(app, id, limit)? {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(app.trim_closed(budget))
    }
    pub fn unload_others(&self, app: &mut AppFacade, keep: SessionId) -> io::Result<usize> {
        if app.privacy(keep).is_none() {
            return Ok(0);
        }
        let ids = app.loaded_except(keep);
        for &id in &ids {
            self.unload(app, id)?;
        }
        Ok(ids.len())
    }
    pub fn tick(
        &self,
        app: &mut AppFacade,
        policy: UnloadPolicy,
        used: u64,
    ) -> io::Result<Option<SessionId>> {
        let id = app.unload_candidate(policy, used);
        if let Some(id) = id {
            self.unload(app, id)?;
        }
        Ok(id)
    }
}
