//! Deterministic fixtures shared by the Rust contract tests and the opt-in WebKit run.
use std::sync::atomic::{AtomicBool, Ordering};
use std::{num::NonZeroU32, sync::Arc, time::Duration};

use super::{
    dto::{Error, Result},
    session::{Previews, Session},
};
use async_trait::async_trait;
use booru_api::fake::FakeProvider;
use booru_core::{
    AppFacade, Original, OriginalBody, OriginalError, OriginalSource, PageRequest, Post, PostId,
    PostPage, Provider, ProviderError, Rating, RatingSelection, SearchQuery, SiteId, SkipReason,
    SkippedPost, Tag, TagSuggestion, ThumbnailError, ThumbnailSource,
};
use booru_storage::{AppPaths, DiskDownloadStore};

const PNG: &[u8] = include_bytes!("../../icons/icon.png");

fn provider(name: &str) -> Result<Arc<dyn Provider>> {
    if !matches!(name, "danbooru" | "yande.re" | "gelbooru") {
        return Err(Error::UnknownSite);
    }
    let site = SiteId::new(name).unwrap();
    let mut provider = FakeProvider::new(site.clone());
    let post = |number, rating, media: bool| {
        Post::new(
            PostId {
                site: site.clone(),
                number,
            },
            vec![Tag::new("sky").unwrap()],
            rating,
            media.then(|| format!("fixture://preview/{number}")),
            media.then(|| format!("fixture://original/{number}")),
        )
    };
    let page = PostPage {
        posts: vec![
            post(1, Rating::Explicit, true),
            post(
                u64::MAX,
                if name == "yande.re" {
                    Rating::Safe
                } else {
                    Rating::General
                },
                true,
            ),
            post(3, Rating::General, false),
        ],
        skipped: vec![SkippedPost {
            id: Some(4),
            reason: SkipReason::UnknownRating { code: "?".into() },
        }],
        has_next: true,
    };
    for ratings in [
        RatingSelection::Explicit([Rating::General].into()),
        RatingSelection::Explicit([Rating::Safe].into()),
        RatingSelection::Default,
        RatingSelection::Explicit([Rating::Explicit].into()),
    ] {
        let query = SearchQuery {
            tags: vec![],
            ratings,
        };
        for (number, posts) in [(1, page.clone()), (2, PostPage::default())] {
            provider.set_search(
                query.clone(),
                PageRequest {
                    number: NonZeroU32::new(number).unwrap(),
                    size: NonZeroU32::new(10).unwrap(),
                },
                Ok(posts),
            );
        }
    }
    provider.set_suggestions(
        "sk",
        NonZeroU32::new(10).unwrap(),
        Ok(vec![TagSuggestion {
            category: None,
            name: Tag::new("sky").unwrap(),
            post_count: Some(u64::MAX),
        }]),
    );
    Ok(Arc::new(GalleryProvider {
        fixture: provider,
        failed: AtomicBool::new(false),
    }))
}

// Preserve the small bridge smoke scenario and generate long feeds on demand.
struct GalleryProvider {
    fixture: FakeProvider,
    failed: AtomicBool,
}

#[async_trait]
impl Provider for GalleryProvider {
    fn site_id(&self) -> &SiteId {
        self.fixture.site_id()
    }

    async fn suggest_tags(
        &self,
        prefix: &str,
        limit: NonZeroU32,
    ) -> std::result::Result<Vec<TagSuggestion>, ProviderError> {
        if prefix == "sk" {
            return self.fixture.suggest_tags(prefix, limit).await;
        }
        Ok(["sky", "skyline", "blue_sky", "clouds"]
            .iter()
            .filter(|name| name.starts_with(prefix))
            .take(limit.get() as usize)
            .map(|name| TagSuggestion {
                category: None,
                name: Tag::new(name).unwrap(),
                post_count: None,
            })
            .collect())
    }

    async fn search(
        &self,
        query: &SearchQuery,
        page: PageRequest,
    ) -> std::result::Result<PostPage, ProviderError> {
        if page.size == NonZeroU32::MIN
            && let [tag] = query.tags.as_slice()
            && let Some(number) = tag
                .as_str()
                .strip_prefix("id:")
                .and_then(|n| n.parse::<u64>().ok())
        {
            let mut posts = PostPage::default();
            let rating = if number == 1 {
                Rating::Explicit
            } else if self.site_id().as_str() == "yande.re" {
                Rating::Safe
            } else {
                Rating::General
            };
            if query.ratings.allows(rating) {
                posts.posts.push(
                    Post::new(
                        PostId {
                            site: self.site_id().clone(),
                            number,
                        },
                        vec![Tag::new("sky").unwrap()],
                        rating,
                        Some("fixture://preview/bookmark".into()),
                        (number != 43).then(|| "fixture://original/bookmark.png".into()),
                    )
                    .with_sample(Some("fixture://large/2".into())),
                );
            }
            return Ok(posts);
        }
        if page.size.get() != 50 {
            return self.fixture.search(query, page).await;
        }
        let tag = query.tags.first().map(Tag::as_str).unwrap_or("");
        if tag == "panelquality" {
            return booru_api::fake::panel_preview_posts(self.site_id(), page);
        }
        if tag == "service503" {
            return Err(ProviderError::Http {
                status: 503,
                retry_after: Some(Duration::from_secs(3)),
            });
        }
        if tag == "inflight" {
            tokio::time::sleep(Duration::from_millis(650)).await;
        }
        let n = page.number.get();
        if tag == "clipboard" && self.site_id().as_str() == "danbooru" {
            let mut result = PostPage::default();
            if n == 1 && query.ratings.allows(Rating::General) {
                for (number, tags, original) in [
                    (
                        u64::MAX,
                        vec![Tag::new("небо").unwrap(), Tag::new("星𠮷").unwrap()],
                        Some("https://cdn.donmai.us/original/clipboard.png".into()),
                    ),
                    (3, vec![], None),
                ] {
                    result.posts.push(Post::new(
                        PostId {
                            site: self.site_id().clone(),
                            number,
                        },
                        tags,
                        Rating::General,
                        Some(format!("fixture://gallery/{number}")),
                        original,
                    ));
                }
            }
            return Ok(result);
        }
        let pages = match tag {
            "" => 200,
            "overlap" => 2,
            "networkdown" | "playback" | "video_marker" => 1,
            "sky" | "skyline" | "blue_sky" | "clouds" | "retry" | "gap" => 3,
            _ => 0,
        };
        if n > pages {
            return Ok(PostPage::default());
        }
        if tag == "retry" && n == 2 && !self.failed.swap(true, Ordering::Relaxed) {
            return Err(ProviderError::Transport(booru_core::TransportKind::Other));
        }
        let base = if self.site_id().as_str() != "yande.re" {
            Rating::General
        } else {
            Rating::Safe
        };
        let allowed: Vec<_> = [
            base,
            Rating::Sensitive,
            Rating::Questionable,
            Rating::Explicit,
        ]
        .into_iter()
        .filter(|&r| (base == Rating::General || r != Rating::Sensitive) && query.ratings.allows(r))
        .collect();
        if allowed.is_empty() {
            return Ok(PostPage::default());
        }
        let mut result = PostPage {
            has_next: n < pages,
            ..Default::default()
        };
        if tag == "video_marker" {
            use booru_core::MediaKind::{Animation, Image, Video};
            for (index, (kind, tags, preview, original)) in [
                (
                    Some(Video),
                    "",
                    "fixture://gallery/1",
                    "fixture://playback/1",
                ),
                (
                    Some(Image),
                    "video",
                    "fixture://gallery/1",
                    "fixture://gallery/1",
                ),
                (
                    Some(Animation),
                    "animation",
                    "fixture://gallery/1",
                    "fixture://playback/3",
                ),
                (
                    None,
                    "video animation",
                    "fixture://gallery/1",
                    "fixture://playback/unknown.webm",
                ),
                (
                    Some(Video),
                    "animation",
                    "fixture://offline",
                    "fixture://playback/2",
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let mut post = Post::new(
                    PostId {
                        site: self.site_id().clone(),
                        number: index as u64 + 1,
                    },
                    tags.split_whitespace()
                        .map(|tag| Tag::new(tag).unwrap())
                        .collect(),
                    allowed[0],
                    Some(preview.into()),
                    Some(original.into()),
                );
                post.media.kind = kind;
                result.posts.push(post);
            }
            return Ok(result);
        }
        if tag == "gap" && n == 2 {
            return Ok(result);
        }
        let limit = match (tag, n) {
            ("playback", _) => 7,
            ("overlap", 1) => 43,
            ("overlap", _) => 1,
            _ => 50,
        };
        for i in 1..=limit {
            let number = u64::from(n - 1) * 49 + i;
            if tag == "playback" {
                let mut post = Post::new(
                    PostId {
                        site: self.site_id().clone(),
                        number: 1000 + number,
                    },
                    vec![],
                    base,
                    Some(format!("fixture://gallery/{number}")),
                    Some(format!("fixture://playback/{number}")),
                );
                post.media.kind = match number {
                    1 | 2 | 7 => Some(booru_core::MediaKind::Video),
                    3..=5 => Some(booru_core::MediaKind::Animation),
                    _ => None,
                };
                result.posts.push(post);
                continue;
            }
            let rating = allowed[number as usize % allowed.len()];
            let id = PostId {
                site: self.site_id().clone(),
                number,
            };
            result.posts.push(
                Post::new(
                    id,
                    if tag == "overlap" {
                        match number {
                            1 => vec!["cat", "white"],
                            2 => vec!["cat"],
                            3 => vec!["white"],
                            _ => vec!["sky"],
                        }
                    } else {
                        vec![
                            "sky",
                            "clouds",
                            "landscape",
                            "sunset",
                            "mountains",
                            "outdoors",
                        ]
                    }
                    .into_iter()
                    .map(|s| Tag::new(s).unwrap())
                    .collect(),
                    rating,
                    if tag == "networkdown" {
                        Some("fixture://offline".into())
                    } else {
                        (number % 41 != 0).then(|| format!("fixture://gallery/{number}"))
                    },
                    (number % 10 != 6).then(|| format!("fixture://file/{number}")),
                )
                .with_sample((number % 10 != 5).then(|| format!("fixture://large/{number}"))),
            );
        }
        Ok(result)
    }
}

#[derive(Default)]
struct Media {
    failed: AtomicBool,
}

fn large(number: usize) -> &'static [u8] {
    let images: [&[u8]; 6] = [
        include_bytes!("samples/large-wide.webp"),
        include_bytes!("samples/large-portrait.webp"),
        include_bytes!("samples/large-landscape.webp"),
        include_bytes!("samples/large-square.webp"),
        include_bytes!("samples/large-tall.webp"),
        include_bytes!("samples/large-vertical.webp"),
    ];
    images[(number + number / 7) % images.len()]
}

#[async_trait]
impl ThumbnailSource for Media {
    async fn fetch(&self, url: &str) -> std::result::Result<Vec<u8>, ThumbnailError> {
        if let Some(path) = url.strip_prefix("https://img4.gelbooru.com/panel-fixture/") {
            let (kind, file) = path.split_once('/').unwrap();
            let number: usize = file.split_once('.').unwrap().0.parse().unwrap();
            return match kind {
                "original" => match number {
                    4 => Ok(PNG[..32].to_vec()),
                    5 => Ok(vec![0; booru_core::MAX_THUMBNAIL_BYTES + 1]),
                    7 | 8 => panic!("a known video original is not a still preview"),
                    10 => Err(ThumbnailError::InvalidResponse(
                        booru_core::ResponseIssue::Html,
                    )),
                    _ => Ok(PNG.to_vec()),
                },
                "sample" if number == 2 => panic!("the absent sample must not be fetched"),
                "sample" => Ok(large(number).to_vec()),
                "thumbnail" => Ok(include_bytes!("samples/wide.webp").to_vec()),
                _ => panic!("unknown panel preview rendition"),
            };
        }
        if let Some(number) = url
            .strip_prefix("fixture://large/")
            .and_then(|v| v.parse::<usize>().ok())
        {
            tokio::time::sleep(Duration::from_millis(180)).await;
            if number % 10 == 7 {
                return Err(ThumbnailError::Empty);
            }
            return Ok(large(number).to_vec());
        }
        match url {
            "fixture://offline" => Err(ThumbnailError::Transport(
                booru_core::TransportKind::NetworkUnavailable,
            )),
            "fixture://preview/1" => Ok(include_bytes!("../bench/images/a.jpg").to_vec()),
            "fixture://preview/18446744073709551615" | "fixture://preview/bookmark" => {
                Ok(PNG.to_vec())
            }
            _ => {
                let number = url
                    .strip_prefix("fixture://gallery/")
                    .and_then(|s| s.parse::<usize>().ok())
                    .ok_or(ThumbnailError::Empty)?;
                let samples: [&[u8]; 6] = [
                    include_bytes!("samples/wide.webp"),
                    include_bytes!("samples/portrait.webp"),
                    include_bytes!("samples/landscape.webp"),
                    include_bytes!("samples/square.webp"),
                    include_bytes!("samples/tall.webp"),
                    include_bytes!("samples/vertical.webp"),
                ];
                Ok(samples[(number + number / 7) % samples.len()].to_vec())
            }
        }
    }
}
struct Body {
    bytes: &'static [u8],
    offset: usize,
    chunk: usize,
    known: bool,
}
#[async_trait]
impl OriginalBody for Body {
    fn content_length(&self) -> Option<u64> {
        self.known.then_some(self.bytes.len() as u64)
    }
    async fn next_chunk(&mut self) -> std::result::Result<Option<Vec<u8>>, OriginalError> {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if self.offset == self.bytes.len() {
            return Ok(None);
        }
        let start = self.offset;
        self.offset = (start + self.chunk).min(self.bytes.len());
        Ok(Some(self.bytes[start..self.offset].to_vec()))
    }
}
#[async_trait]
impl OriginalSource for Media {
    async fn open(&self, url: &str) -> std::result::Result<Original, OriginalError> {
        if let Some(index) = url.strip_prefix("fixture://playback/") {
            let (bytes, ext): (&'static [u8], &str) = match index {
                "1" | "6" => (include_bytes!("samples/playback.webm"), "webm"),
                "2" => (include_bytes!("samples/playback.mp4"), "mp4"),
                "3" => (include_bytes!("samples/playback.gif"), "gif"),
                "4" => (include_bytes!("samples/playback.webp"), "webp"),
                "5" => (include_bytes!("samples/playback.apng"), "png"),
                _ => (b"truncated", "webm"),
            };
            return Ok(Original {
                extension: Some(ext.into()),
                body: Box::new(Body {
                    bytes,
                    offset: 0,
                    chunk: bytes.len(),
                    known: true,
                }),
            });
        }
        if let Some(number) = url
            .strip_prefix("fixture://large/")
            .and_then(|v| v.parse::<usize>().ok())
        {
            if number % 10 == 7 {
                return Err(OriginalError::Empty);
            }
            let bytes = large(number);
            return Ok(Original {
                extension: Some("webp".into()),
                body: Box::new(Body {
                    bytes,
                    offset: 0,
                    chunk: bytes.len(),
                    known: true,
                }),
            });
        }
        let n = url
            .strip_prefix("fixture://file/")
            .and_then(|s| s.parse::<usize>().ok());
        let (bytes, ext, steps, known) = if let Some(n) = n {
            match n % 10 {
                3 if !self.failed.swap(true, Ordering::Relaxed) => {
                    return Err(OriginalError::HttpStatus(503));
                }
                4 => return Err(OriginalError::HttpStatus(404)),
                _ => {}
            }
            (
                large(n),
                "webp",
                if matches!(n % 10, 1 | 2) { 60 } else { 3 },
                n % 10 != 2,
            )
        } else {
            (PNG, "png", 1, true)
        };
        Ok(Original {
            extension: Some(ext.into()),
            body: Box::new(Body {
                bytes,
                offset: 0,
                chunk: bytes.len().div_ceil(steps),
                known,
            }),
        })
    }
}

pub fn start(previews: Previews) -> Result<Session> {
    #[cfg(feature = "bridge-offline")]
    let supplied = std::env::var_os("BOORU_SETTINGS_PROFILE").map(std::path::PathBuf::from);
    #[cfg(not(feature = "bridge-offline"))]
    let supplied: Option<std::path::PathBuf> = None;
    let root = if supplied.is_none() {
        Some(
            tempfile::Builder::new()
                .prefix("boorur-bridge-")
                .tempdir()
                .map_err(|_| Error::Unavailable)?,
        )
    } else {
        None
    };
    let dir = supplied
        .as_deref()
        .or_else(|| root.as_ref().map(tempfile::TempDir::path))
        .filter(|dir| dir.is_absolute() && dir.is_dir())
        .ok_or(Error::Unavailable)?;
    let paths = AppPaths::new(dir.join("config"), dir.join("data"), dir.join("cache"));
    std::fs::create_dir_all(paths.downloads_dir()).map_err(|_| Error::InvalidFolder)?;
    let paths = booru_storage::open_profile(&paths).map_err(|_| Error::Unavailable)?;
    let (cache, preferences) = super::session::storage::cache(&paths)?;
    let media = Arc::new(Media::default());
    let store = Arc::new(DiskDownloadStore::from_paths(&paths));
    let facade = AppFacade::new(media.clone(), Arc::new(cache.clone()), media, store);
    let mut session = Session::new(
        facade,
        (cache, preferences),
        &paths,
        Some(paths.downloads_dir()),
        previews,
        provider,
    )?;
    session.offline_root = root;
    Ok(session)
}

#[cfg(windows)]
pub(super) fn cleanup(root: tempfile::TempDir) {
    // Background jobs can still hold SQLite handles when the session is dropped.
    let path = root.keep();
    tauri::async_runtime::spawn(async move {
        for _ in 0..100 {
            match std::fs::remove_dir_all(&path) {
                Ok(()) => return,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
                Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        }
    });
}
