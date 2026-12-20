//! A small local catalogue for exercising the wire contract without contacting a site.
use std::{num::NonZeroU32, sync::Arc, time::Duration};

use async_trait::async_trait;
use booru_api::{danbooru, fake::FakeProvider, yandere};
use booru_core::{
    AppFacade, Original, OriginalBody, OriginalError, OriginalSource, PageRequest, Post, PostId,
    PostPage, Provider, ProviderError, Rating, SearchQuery, SiteCapabilities, SiteId, SkipReason,
    SkippedPost, Tag, TagSuggestion, ThumbnailError, ThumbnailSource,
};
use booru_storage::{
    AppConfig, AppPaths, CachePolicy, CacheStore, DiskDownloadStore, DiskThumbnailCache, FileStore,
    MetadataStore,
};

use crate::{application::Application, protocol::Error};

pub fn application() -> Result<Application, Box<dyn std::error::Error>> {
    let paths = AppPaths::discover()?;
    let config = AppConfig::load(&paths)?;
    let local = AppPaths::new(
        paths.config_dir(),
        paths.data_dir().join("offline"),
        paths.cache_dir().join("offline"),
    );
    // The wire format promises a JSON string containing the exact saved path.
    local
        .downloads_dir()
        .to_str()
        .ok_or("offline download directory must be UTF-8")?;
    let cache = DiskThumbnailCache::new(CacheStore::open(&local, CachePolicy::default())?);
    let store = DiskDownloadStore::new(FileStore::new(&local), MetadataStore::open(&local)?);
    let media = Arc::new(LocalMedia);
    let app = AppFacade::new(media.clone(), Arc::new(cache), media, Arc::new(store));
    Ok(Application::new(
        app,
        config.ratings,
        open,
        local.downloads_dir(),
    ))
}

struct Catalog {
    suggestions: FakeProvider,
    rows: Vec<Result<Post, SkippedPost>>,
}

fn open(site: &str) -> Result<Arc<dyn Provider>, Error> {
    let (caps, safe) = match site {
        "danbooru" => (
            danbooru::capabilities(danbooru::AccountAccess::Anonymous),
            Rating::General,
        ),
        "gelbooru" => (SiteCapabilities::default(), Rating::General),
        "yande.re" => (yandere::capabilities(), Rating::Safe),
        _ => {
            return Err(Error::new(
                "unknown_site",
                "expected yande.re, danbooru or gelbooru",
            ));
        }
    };
    let site = SiteId::new(site).unwrap();
    let sky = Tag::new("sky").unwrap();
    let mut suggestions = FakeProvider::with_capabilities(site.clone(), caps);
    for prefix in ["sk", "sky"] {
        for limit in 1..=20 {
            let limit = NonZeroU32::new(limit).unwrap();
            suggestions.set_suggestions(
                prefix,
                limit,
                Ok(vec![TagSuggestion {
                    category: None,
                    name: sky.clone(),
                    post_count: Some(3),
                }]),
            );
        }
    }
    let post = |number, rating, preview: Option<&str>, original: Option<&str>| {
        Ok(Post::new(
            PostId {
                site: site.clone(),
                number,
            },
            vec![sky.clone()],
            rating,
            preview.map(String::from),
            original.map(String::from),
        ))
    };
    Ok(Arc::new(Catalog {
        suggestions,
        rows: vec![
            post(101, safe, Some("local:preview"), Some("local:original")),
            post(
                102,
                Rating::Explicit,
                Some("local:hidden-preview"),
                Some("local:hidden-original"),
            ),
            Err(SkippedPost {
                id: Some(103),
                reason: SkipReason::UnknownRating { code: "?".into() },
            }),
            post(104, safe, None, None),
        ],
    }))
}

#[async_trait]
impl Provider for Catalog {
    fn site_id(&self) -> &SiteId {
        self.suggestions.site_id()
    }
    fn capabilities(&self) -> SiteCapabilities {
        self.suggestions.capabilities()
    }

    async fn suggest_tags(
        &self,
        prefix: &str,
        limit: NonZeroU32,
    ) -> Result<Vec<TagSuggestion>, ProviderError> {
        if "sky".starts_with(prefix) {
            self.suggestions.suggest_tags(prefix, limit).await
        } else {
            Ok(vec![])
        }
    }

    async fn search(
        &self,
        query: &SearchQuery,
        page: PageRequest,
    ) -> Result<PostPage, ProviderError> {
        self.capabilities()
            .validate_search(query.tags.len(), page.size)?;
        // Every source row (including the skipped one) is tagged "sky". The mixed
        // ratings exercise the facade's client filter on a single source page.
        if query.tags.iter().any(|tag| tag.as_str() != "sky") {
            return Ok(PostPage::default());
        }
        let size = u64::from(page.size.get());
        let start = u64::from(page.number.get() - 1) * size;
        let end = start + size;
        let mut result = PostPage {
            has_next: end < self.rows.len() as u64,
            ..PostPage::default()
        };
        for (index, row) in self.rows.iter().enumerate() {
            if (start..end).contains(&(index as u64)) {
                match row {
                    Ok(post) => result.posts.push(post.clone()),
                    Err(skip) => result.skipped.push(skip.clone()),
                }
            }
        }
        Ok(result)
    }
}

struct LocalMedia;

#[async_trait]
impl ThumbnailSource for LocalMedia {
    async fn fetch(&self, url: &str) -> Result<Vec<u8>, ThumbnailError> {
        match url {
            "local:preview" | "local:hidden-preview" => Ok(url.as_bytes().to_vec()),
            _ => Err(ThumbnailError::Transport(booru_core::TransportKind::Other)),
        }
    }
}

#[async_trait]
impl OriginalSource for LocalMedia {
    async fn open(&self, url: &str) -> Result<Original, OriginalError> {
        match url {
            "local:original" | "local:hidden-original" => Ok(Original {
                extension: Some("bin".into()),
                body: Box::new(LocalBody { chunk: 0 }),
            }),
            _ => Err(OriginalError::InvalidUrl),
        }
    }
}

const CHUNKS: [&[u8]; 2] = [b"offline ", b"original\n"];

struct LocalBody {
    chunk: usize,
}

#[async_trait]
impl OriginalBody for LocalBody {
    fn content_length(&self) -> Option<u64> {
        Some(CHUNKS.iter().map(|chunk| chunk.len() as u64).sum())
    }

    async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, OriginalError> {
        // Leave progress observable between writes in a scripted session.
        if self.chunk == 1 {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        let bytes = CHUNKS.get(self.chunk).map(|chunk| chunk.to_vec());
        self.chunk += 1;
        Ok(bytes)
    }
}
