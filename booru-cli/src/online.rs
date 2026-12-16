//! Anonymous site adapters and application media stores.
use std::sync::Arc;

use booru_api::{
    danbooru::DanbooruProvider, download::HttpOriginalSource, thumbnails::HttpThumbnailSource,
    yandere::YandereProvider,
};
use booru_core::{AppFacade, Provider};
use booru_storage::{
    AppConfig, AppPaths, CachePolicy, CacheStore, DiskDownloadStore, DiskThumbnailCache,
};

use crate::{application::Application, protocol::Error};

pub fn application() -> Result<Application, Box<dyn std::error::Error>> {
    with_providers(&AppPaths::discover()?, open)
}

fn with_providers(
    paths: &AppPaths,
    open: impl Fn(&str) -> Result<Arc<dyn Provider>, Error> + 'static,
) -> Result<Application, Box<dyn std::error::Error>> {
    let config = AppConfig::load(paths)?;
    let cache = DiskThumbnailCache::new(CacheStore::open(paths, CachePolicy::default())?);
    let app = AppFacade::new(
        Arc::new(HttpThumbnailSource::new()?),
        Arc::new(cache),
        Arc::new(HttpOriginalSource::new()?),
        Arc::new(DiskDownloadStore::from_paths(paths)),
    );
    Ok(Application::new(
        app,
        config.ratings,
        open,
        paths.downloads_dir(),
    ))
}

fn open(site: &str) -> Result<Arc<dyn Provider>, Error> {
    match site {
        "yande.re" => Ok(Arc::new(YandereProvider::new()?)),
        "danbooru" => Ok(Arc::new(DanbooruProvider::new()?)),
        _ => Err(Error::new("unknown_site", "expected yande.re or danbooru")),
    }
}

#[cfg(test)]
#[path = "../tests/online/session.rs"]
mod tests;
