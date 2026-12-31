use crate::RatingMappingError;
use booru_core::{Rating, SiteCapabilities};

/// Numeric ceilings remain unknown until verified for the site's endpoints.
pub fn capabilities() -> SiteCapabilities {
    SiteCapabilities::default()
}

pub fn map_rating(code: &str) -> Result<Rating, RatingMappingError> {
    match code {
        "s" => Ok(Rating::Safe),
        "q" => Ok(Rating::Questionable),
        "e" => Ok(Rating::Explicit),
        _ => Err(RatingMappingError {
            site: "yande.re",
            code: code.to_owned(),
        }),
    }
}

mod request;
pub(super) mod response;

use std::num::NonZeroU32;
use std::time::Duration;

use async_trait::async_trait;
use booru_core::{
    PageRequest, PostPage, Provider, ProviderError, SearchQuery, SiteId, TagSuggestion,
};
use reqwest::{Client, Response, Url};

/// Sends a yande.re GET request. Tests can replay HTTP responses in memory.
#[async_trait]
pub trait YandereTransport: Send + Sync {
    async fn get_response(&self, url: Url) -> Result<Response, ProviderError>;
}

#[async_trait]
impl YandereTransport for Client {
    async fn get_response(&self, url: Url) -> Result<Response, ProviderError> {
        crate::count_request(false);
        self.get(url)
            .send()
            .await
            .map_err(crate::error::provider_transport)
    }
}

pub struct YandereProvider<T = Client> {
    site: SiteId,
    transport: T,
}

impl YandereProvider {
    pub fn new() -> Result<Self, ProviderError> {
        let client = Client::builder()
            .user_agent(concat!("boorur/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(crate::error::provider_transport)?;
        Ok(Self::with_transport(client))
    }
}

impl<T: YandereTransport> YandereProvider<T> {
    pub fn with_transport(transport: T) -> Self {
        Self {
            site: SiteId::new("yande.re").expect("valid site identifier"),
            transport,
        }
    }
}

#[async_trait]
impl<T: YandereTransport> Provider for YandereProvider<T> {
    fn site_id(&self) -> &SiteId {
        &self.site
    }

    fn capabilities(&self) -> SiteCapabilities {
        capabilities()
    }

    async fn search(
        &self,
        query: &SearchQuery,
        page: PageRequest,
    ) -> Result<PostPage, ProviderError> {
        self.capabilities()
            .validate_search(query.tags.len(), page.size)?;
        let Some(url) = request::search(query, page) else {
            return Ok(PostPage::default());
        };
        let response = self.transport.get_response(url).await?;
        response::posts(
            &self.site,
            &crate::response::body(response).await?,
            page.size,
        )
    }

    async fn suggest_tags(
        &self,
        prefix: &str,
        limit: NonZeroU32,
    ) -> Result<Vec<TagSuggestion>, ProviderError> {
        self.capabilities().validate_suggestions(limit)?;
        let url = request::suggestions(prefix, limit);
        let response = self.transport.get_response(url).await?;
        response::suggestions(&crate::response::body(response).await?, prefix, limit)
    }
}
