use async_trait::async_trait;
use booru_core::*;
use booru_storage::*;
use std::{
    num::NonZeroU32,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
use tokio::sync::Semaphore;
pub struct Catalog(pub Post);
impl Catalog {
    pub fn new() -> Arc<Self> {
        Arc::new(Self(Post::new(
            PostId {
                site: SiteId::new("one").unwrap(),
                number: 7,
            },
            ["skyline", "night", "skyline"]
                .map(|s| Tag::new(s).unwrap())
                .into(),
            Rating::General,
            Some("preview".into()),
            Some("original".into()),
        )))
    }
}

#[async_trait]
impl Provider for Catalog {
    fn site_id(&self) -> &SiteId {
        &self.0.id.site
    }
    async fn suggest_tags(
        &self,
        prefix: &str,
        _: NonZeroU32,
    ) -> Result<Vec<TagSuggestion>, ProviderError> {
        assert_eq!(prefix, "sky");
        Ok(vec![TagSuggestion {
            category: None,
            name: self.0.tags[0].name.clone(),
            post_count: Some(5),
        }])
    }
    async fn search(
        &self,
        query: &SearchQuery,
        page: PageRequest,
    ) -> Result<PostPage, ProviderError> {
        assert_eq!(query.tags, std::slice::from_ref(&self.0.tags[0].name));
        assert_eq!(page.number.get(), 1);
        Ok(PostPage {
            posts: vec![self.0.clone()],
            ..Default::default()
        })
    }
}

pub struct Media {
    thumbnail: &'static [u8],
    pub thumbnails: AtomicUsize,
    pub originals: AtomicUsize,
    pub finish: Arc<Semaphore>,
}
impl Media {
    pub fn new() -> Arc<Self> {
        Self::with_thumbnail(b"thumbnail")
    }

    pub fn with_thumbnail(thumbnail: &'static [u8]) -> Arc<Self> {
        Arc::new(Self {
            thumbnail,
            thumbnails: AtomicUsize::new(0),
            originals: AtomicUsize::new(0),
            finish: Arc::new(Semaphore::new(0)),
        })
    }
}

#[async_trait]
impl ThumbnailSource for Media {
    async fn fetch(&self, url: &str) -> Result<Vec<u8>, ThumbnailError> {
        assert_eq!(url, "preview");
        self.thumbnails.fetch_add(1, Ordering::Relaxed);
        Ok(self.thumbnail.into())
    }
}

struct Body {
    chunks: std::array::IntoIter<&'static [u8], 2>,
    pub finish: Arc<Semaphore>,
}
#[async_trait]
impl OriginalBody for Body {
    fn content_length(&self) -> Option<u64> {
        Some(8)
    }
    async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, OriginalError> {
        if self.chunks.len() == 1 {
            self.finish.acquire().await.unwrap().forget();
        }
        Ok(self.chunks.next().map(<[u8]>::to_vec))
    }
}
#[async_trait]
impl OriginalSource for Media {
    async fn open(&self, url: &str) -> Result<Original, OriginalError> {
        assert_eq!(url, "original");
        self.originals.fetch_add(1, Ordering::Relaxed);
        Ok(Original {
            extension: Some("png".into()),
            body: Box::new(Body {
                chunks: [b"orig".as_slice(), b"inal"].into_iter(),
                finish: self.finish.clone(),
            }),
        })
    }
}

pub fn paths(root: &Path) -> AppPaths {
    AppPaths::new(root.join("config"), root.join("data"), root.join("cache"))
}

pub fn app(paths: &AppPaths, media: &Arc<Media>) -> AppFacade {
    let cache = DiskThumbnailCache::new(CacheStore::open(paths, CachePolicy::default()).unwrap());
    let store = DiskDownloadStore::new(FileStore::new(paths), MetadataStore::open(paths).unwrap());
    AppFacade::new(
        media.clone(),
        Arc::new(cache),
        media.clone(),
        Arc::new(store),
    )
}
