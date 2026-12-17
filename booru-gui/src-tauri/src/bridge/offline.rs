//! Deterministic fixtures shared by the Rust contract tests and the opt-in WebKit run.
use std::{num::NonZeroU32, sync::Arc, time::Duration};

use super::{
    dto::{Error, Result},
    session::{Previews, Session},
};
use async_trait::async_trait;
use booru_api::fake::FakeProvider;
use booru_core::{
    AppFacade, Original, OriginalBody, OriginalError, OriginalSource, PageRequest, Post, PostId,
    PostPage, Provider, Rating, RatingSelection, SearchQuery, SiteId, SkipReason, SkippedPost, Tag,
    TagSuggestion, ThumbnailError, ThumbnailSource,
};
use booru_storage::{AppPaths, CachePolicy, CacheStore, DiskDownloadStore, DiskThumbnailCache};

const PNG: &[u8] = include_bytes!("../../icons/icon.png");

fn provider(name: &str) -> Result<Arc<dyn Provider>> {
    if !matches!(name, "danbooru" | "yande.re") {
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
            post(u64::MAX, Rating::Safe, true),
            post(3, Rating::General, false),
        ],
        skipped: vec![SkippedPost {
            id: Some(4),
            reason: SkipReason::UnknownRating { code: "?".into() },
        }],
        has_next: true,
    };
    for ratings in [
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
            name: Tag::new("sky").unwrap(),
            post_count: Some(u64::MAX),
        }]),
    );
    Ok(Arc::new(provider))
}

struct Media;

#[async_trait]
impl ThumbnailSource for Media {
    async fn fetch(&self, url: &str) -> std::result::Result<Vec<u8>, ThumbnailError> {
        match url {
            "fixture://preview/1" => Ok(include_bytes!("../bench/images/a.jpg").to_vec()),
            "fixture://preview/18446744073709551615" => Ok(PNG.to_vec()),
            _ => Err(ThumbnailError::Empty),
        }
    }
}
struct Body(Option<Vec<u8>>);
#[async_trait]
impl OriginalBody for Body {
    fn content_length(&self) -> Option<u64> {
        Some(PNG.len() as u64)
    }
    async fn next_chunk(&mut self) -> std::result::Result<Option<Vec<u8>>, OriginalError> {
        tokio::time::sleep(Duration::from_millis(100)).await;
        Ok(self.0.take())
    }
}
#[async_trait]
impl OriginalSource for Media {
    async fn open(&self, _: &str) -> std::result::Result<Original, OriginalError> {
        Ok(Original {
            extension: Some("png".into()),
            body: Box::new(Body(Some(PNG.to_vec()))),
        })
    }
}

pub fn start(previews: Previews) -> Result<Session> {
    let root = tempfile::Builder::new()
        .prefix("boorur-bridge-")
        .tempdir()
        .map_err(|_| Error::Unavailable)?;
    let dir = root.path();
    let paths = AppPaths::new(dir.join("config"), dir.join("data"), dir.join("cache"));
    let cache = CacheStore::open(&paths, CachePolicy::default()).map_err(|_| Error::Unavailable)?;
    let media = Arc::new(Media);
    let facade = AppFacade::new(
        media.clone(),
        Arc::new(DiskThumbnailCache::new(cache)),
        media,
        Arc::new(DiskDownloadStore::from_paths(&paths)),
    );
    let mut session = Session::new(facade, RatingSelection::Default, true, previews, provider);
    session.offline_root = Some(root);
    Ok(session)
}
