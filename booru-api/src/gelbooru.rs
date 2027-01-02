//! Authenticated Gelbooru DAPI. Media use the separate anonymous sources.
mod request;
pub(super) mod response;

use std::{num::NonZeroU32, time::Duration};

use async_trait::async_trait;
use booru_core::{
    PageRequest, PostPage, Provider, ProviderError, Rating, SearchQuery, SiteId, TagSuggestion,
};
use reqwest::{Client, Response, Url};

use crate::RatingMappingError;

pub const SITE: &str = "gelbooru";
const RATINGS: [(Rating, &str); 4] = [
    (Rating::General, "general"),
    (Rating::Sensitive, "sensitive"),
    (Rating::Questionable, "questionable"),
    (Rating::Explicit, "explicit"),
];

pub fn map_rating(code: &str) -> Result<Rating, RatingMappingError> {
    RATINGS
        .iter()
        .find(|(_, name)| *name == code)
        .map(|(r, _)| *r)
        .ok_or_else(|| RatingMappingError {
            site: SITE,
            code: code.to_owned(),
        })
}

#[async_trait]
pub trait GelbooruTransport: Send + Sync {
    /// The replay boundary only sees public parameters.
    async fn get_response(&self, url: Url) -> Result<Response, ProviderError>;
}

pub struct GelbooruSession {
    client: Client,
    user_id: String,
    api_key: String,
}

#[async_trait]
impl GelbooruTransport for GelbooruSession {
    async fn get_response(&self, mut url: Url) -> Result<Response, ProviderError> {
        if url.origin() != request::endpoint().origin() || url.path() != "/index.php" {
            return Err(ProviderError::AccessDenied { status: None });
        }
        url.query_pairs_mut()
            .append_pair("user_id", &self.user_id)
            .append_pair("api_key", &self.api_key);
        crate::count_request(false);
        self.client
            .get(url)
            .send()
            .await
            .map_err(crate::error::provider_transport)
    }
}

type Categories = std::collections::HashMap<String, booru_core::TagCategory>;

pub struct GelbooruProvider<T = GelbooruSession> {
    categories: std::sync::Mutex<Categories>,
    site: SiteId,
    transport: T,
}

impl GelbooruProvider {
    pub fn new(user_id: &str, api_key: &str) -> Result<Self, ProviderError> {
        let user_id = user_id.trim();
        let api_key = api_key.trim();
        if !user_id.bytes().all(|b| b.is_ascii_digit())
            || user_id.parse::<std::num::NonZeroU64>().is_err()
            || api_key.is_empty()
            || !api_key.bytes().all(|b| b.is_ascii_alphanumeric())
        {
            return Err(ProviderError::AccessDenied { status: None });
        }
        let client = Client::builder()
            .user_agent(concat!("boorur/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .referer(false)
            .build()
            .map_err(crate::error::provider_transport)?;
        Ok(Self::with_transport(GelbooruSession {
            client,
            user_id: user_id.into(),
            api_key: api_key.into(),
        }))
    }
}

impl<T: GelbooruTransport> GelbooruProvider<T> {
    pub fn with_transport(transport: T) -> Self {
        Self {
            site: SiteId::new(SITE).unwrap(),
            categories: Default::default(),
            transport,
        }
    }
    fn remember(&self, tags: &[TagSuggestion]) {
        let mut known = self.categories.lock().unwrap();
        if known.len() + tags.len() > 8192 {
            known.clear();
        }
        for tag in tags {
            if let Some(category) = &tag.category {
                known.insert(tag.name.as_str().to_owned(), category.clone());
            }
        }
    }
    // DAPI posts contain flat tags. Bound the optional lookup to one batch per feed page.
    async fn categorize(
        &self,
        page: &mut PostPage,
        query: &SearchQuery,
    ) -> Result<(), ProviderError> {
        let mut names = Vec::new();
        let mut length = 0;
        {
            let known = self.categories.lock().unwrap();
            for tag in page
                .posts
                .iter()
                .filter(|p| query.ratings.allows(p.rating))
                .flat_map(|p| &p.tags)
            {
                let name = tag.as_str();
                if known.contains_key(name) || names.contains(&name) || length + name.len() > 1600 {
                    continue;
                }
                names.push(name);
                length += name.len() + 1;
                if names.len() == 100 {
                    break;
                }
            }
        }
        if !names.is_empty() {
            let mut url = request::endpoint();
            url.query_pairs_mut()
                .append_pair("s", "tag")
                .append_pair("limit", "100")
                .append_pair("names", &names.join(" "));
            match self.body(url).await {
                Ok(bytes) => {
                    if let Ok(tags) =
                        response::suggestions(&bytes, "", NonZeroU32::new(100).unwrap())
                    {
                        self.remember(&tags);
                    }
                }
                Err(e @ ProviderError::RateLimited { .. }) => return Err(e),
                Err(_) => {}
            }
        }
        let known = self.categories.lock().unwrap();
        for tag in page.posts.iter_mut().flat_map(|p| &mut p.tags) {
            tag.category = known.get(tag.as_str()).cloned();
        }
        Ok(())
    }
    async fn body(&self, url: Url) -> Result<Vec<u8>, ProviderError> {
        let response = self.transport.get_response(url).await?;
        let status = Some(response.status().as_u16());
        let bytes = crate::response::body(response).await?;
        // DAPI may return a plain-text authentication failure with HTTP 200.
        if let Ok(reason) = std::str::from_utf8(&bytes)
            && !reason.trim_start().starts_with('{')
            && [
                "authentication",
                "access denied",
                "invalid api key",
                "unauthorized",
            ]
            .iter()
            .any(|s| reason.to_ascii_lowercase().contains(s))
        {
            return Err(ProviderError::AccessDenied { status });
        }
        Ok(bytes)
    }
}

#[async_trait]
impl<T: GelbooruTransport> Provider for GelbooruProvider<T> {
    fn site_id(&self) -> &SiteId {
        &self.site
    }

    async fn search(
        &self,
        query: &SearchQuery,
        page: PageRequest,
    ) -> Result<PostPage, ProviderError> {
        let Some(url) = request::search(query, page, None) else {
            return Ok(PostPage::default());
        };
        response::posts(&self.site, &self.body(url).await?, page)
    }

    async fn search_feed(
        &self,
        query: &SearchQuery,
        mut page: PageRequest,
        before: Option<u64>,
    ) -> Result<(PostPage, Option<u64>), ProviderError> {
        // An ID boundary can continue the site's default descending ID order.
        // Other sorts and explicit ID expressions keep their existing semantics.
        let by_id = !query.tags.iter().any(|tag| {
            let term = tag
                .as_str()
                .trim_start_matches(['-', '~'])
                .to_ascii_lowercase();
            term.starts_with("id:")
                || (term.starts_with("sort:")
                    && !matches!(term.as_str(), "sort:id" | "sort:id:desc"))
        });
        if !by_id {
            let mut result = self.search(query, page).await?;
            self.categorize(&mut result, query).await?;
            return Ok((result, None));
        }
        if before.is_some() {
            page.number = NonZeroU32::MIN;
        }
        let Some(url) = request::search(query, page, before) else {
            return Ok((PostPage::default(), None));
        };
        let mut result = response::posts(&self.site, &self.body(url).await?, page)?;
        let ids = result
            .posts
            .iter()
            .map(|post| post.id.number)
            .chain(result.skipped.iter().filter_map(|post| post.id));
        let mut oldest = None;
        for id in ids {
            if before.is_some_and(|bound| id >= bound) {
                return Err(ProviderError::InvalidResponse(
                    booru_core::ResponseIssue::Invalid,
                ));
            }
            oldest = Some(oldest.map_or(id, |previous: u64| previous.min(id)));
        }
        if before.is_some() && result.has_next && oldest.is_none() {
            return Err(ProviderError::InvalidResponse(
                booru_core::ResponseIssue::Invalid,
            ));
        }
        self.categorize(&mut result, query).await?;
        Ok((result, oldest))
    }

    async fn suggest_tags(
        &self,
        prefix: &str,
        limit: NonZeroU32,
    ) -> Result<Vec<TagSuggestion>, ProviderError> {
        let url = request::suggestions(prefix, limit);
        let tags = response::suggestions(&self.body(url).await?, prefix, limit)?;
        self.remember(&tags);
        Ok(tags)
    }
}
