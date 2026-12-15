//! Anonymous site adapters and the shared on-disk thumbnail cache.
use std::sync::Arc;

use async_trait::async_trait;
use booru_api::{
    danbooru::DanbooruProvider, thumbnails::HttpThumbnailSource, yandere::YandereProvider,
};
use booru_core::{
    AppFacade, DownloadControl, DownloadError, DownloadStore, DownloadStoreError, Original,
    OriginalError, OriginalSource, Post, PostId, Provider, QueueDownloadStore, SavedFile,
};
use booru_storage::{AppConfig, AppPaths, CachePolicy, CacheStore, DiskThumbnailCache};

use crate::{protocol::Error, session::Session};

pub fn session() -> Result<Session, Box<dyn std::error::Error>> {
    with_providers(&AppPaths::discover()?, open)
}

fn with_providers(
    paths: &AppPaths,
    open: impl Fn(&str) -> Result<Arc<dyn Provider>, Error> + 'static,
) -> Result<Session, Box<dyn std::error::Error>> {
    let config = AppConfig::load(paths)?;
    let cache = DiskThumbnailCache::new(CacheStore::open(paths, CachePolicy::default())?);
    let downloads = Arc::new(UnavailableDownloads);
    let app = AppFacade::new(
        Arc::new(HttpThumbnailSource::new()?),
        Arc::new(cache),
        downloads.clone(),
        downloads,
    );
    Ok(Session::new(app, config.ratings, open, false))
}

fn open(site: &str) -> Result<Arc<dyn Provider>, Error> {
    match site {
        "yande.re" => Ok(Arc::new(YandereProvider::new()?)),
        "danbooru" => Ok(Arc::new(DanbooruProvider::new()?)),
        _ => Err(Error::new("unknown_site", "expected yande.re or danbooru")),
    }
}

// AppFacade takes both download adapters. Browsing can run with only cache access.
struct UnavailableDownloads;

const UNAVAILABLE: &str = "online sessions support browsing only";

#[async_trait]
impl OriginalSource for UnavailableDownloads {
    async fn open(&self, _: &str) -> Result<Original, OriginalError> {
        Err(OriginalError::Request(UNAVAILABLE.into()))
    }
}

#[async_trait]
impl DownloadStore for UnavailableDownloads {
    async fn save_original(&self, _: &PostId, _: Original) -> Result<SavedFile, DownloadError> {
        Err(DownloadError::File(UNAVAILABLE.into()))
    }

    async fn save_metadata(&self, _: &Post) -> Result<(), DownloadStoreError> {
        Err(UNAVAILABLE.into())
    }
}

#[async_trait]
impl QueueDownloadStore for UnavailableDownloads {
    async fn save_controlled(
        &self,
        _: &PostId,
        _: Original,
        _: &DownloadControl,
    ) -> Result<SavedFile, DownloadError> {
        Err(DownloadError::File(UNAVAILABLE.into()))
    }
}

#[cfg(test)]
#[path = "../tests/online/session.rs"]
mod tests;
