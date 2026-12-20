//! Online site adapters and application media stores.
use std::sync::Arc;

use booru_api::gelbooru::{self, GelbooruProvider};
use booru_api::{
    danbooru::DanbooruProvider, download::HttpOriginalSource, thumbnails::HttpThumbnailSource,
    yandere::YandereProvider,
};
use booru_core::{AppFacade, Provider, SiteId};
use booru_storage::{
    AppConfig, AppPaths, CachePolicy, CacheStore, DiskDownloadStore, DiskThumbnailCache,
    open_profile,
};
use booru_storage::{CredentialError, SiteCredentials};

use crate::{application::Application, protocol::Error};

pub fn application() -> Result<Application, Box<dyn std::error::Error>> {
    with_providers(&open_profile(&AppPaths::discover()?)?, open)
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
        gelbooru::SITE => {
            let credentials =
                SiteCredentials::load(&SiteId::new(site).unwrap()).map_err(|e| match e {
                    CredentialError::Missing => Error::new(
                        "credentials_required",
                        "Set up Gelbooru in the desktop app.",
                    ),
                    CredentialError::Unavailable => {
                        Error::new("credential_store", "System credential store unavailable.")
                    }
                    CredentialError::Invalid => Error::new(
                        "invalid_credentials",
                        "Update the Gelbooru account in the desktop app.",
                    ),
                })?;
            Ok(Arc::new(GelbooruProvider::new(
                &credentials.account,
                &credentials.api_key,
            )?))
        }
        _ => Err(Error::new(
            "unknown_site",
            "expected yande.re, danbooru or gelbooru",
        )),
    }
}

#[cfg(test)]
#[path = "../tests/online/session.rs"]
mod tests;

#[tokio::test]
#[ignore = "manual live Gelbooru DAPI check using the configured system keyring"]
async fn live_gelbooru_contract() {
    use booru_core::{PageRequest, Rating, SearchQuery, Tag, search_posts};
    let provider = open("gelbooru").unwrap();
    let query = SearchQuery::new(vec![Tag::new("landscape").unwrap()]);
    let result = search_posts(
        provider.as_ref(),
        &query,
        PageRequest {
            number: 1.try_into().unwrap(),
            size: 2.try_into().unwrap(),
        },
    )
    .await
    .unwrap();
    assert!(!result.posts.is_empty());
    assert!(result.posts.iter().all(|p| p.rating == Rating::General));
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    let tags = provider
        .suggest_tags("landsc", 3.try_into().unwrap())
        .await
        .unwrap();
    assert!(!tags.is_empty() && tags.iter().all(|t| t.name.as_str().starts_with("landsc")));
}
