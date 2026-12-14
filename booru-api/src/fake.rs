//! An offline provider with repeatable, request-specific responses.
use std::collections::HashMap;
use std::num::NonZeroU32;

use async_trait::async_trait;
use booru_core::{
    PageRequest, PostPage, Provider, ProviderError, SearchQuery, SiteId, TagSuggestion,
};

type Responses<K, V> = HashMap<K, Result<V, ProviderError>>;

pub struct FakeProvider {
    site: SiteId,
    searches: HashMap<SearchQuery, Responses<PageRequest, PostPage>>,
    suggestions: HashMap<String, Responses<NonZeroU32, Vec<TagSuggestion>>>,
}

impl FakeProvider {
    pub fn new(site: SiteId) -> Self {
        Self {
            site,
            searches: HashMap::new(),
            suggestions: HashMap::new(),
        }
    }

    pub fn set_search(
        &mut self,
        query: SearchQuery,
        page: PageRequest,
        result: Result<PostPage, ProviderError>,
    ) {
        self.searches.entry(query).or_default().insert(page, result);
    }

    pub fn set_suggestions(
        &mut self,
        prefix: &str,
        limit: NonZeroU32,
        result: Result<Vec<TagSuggestion>, ProviderError>,
    ) {
        self.suggestions
            .entry(prefix.to_owned())
            .or_default()
            .insert(limit, result);
    }
}

#[async_trait]
impl Provider for FakeProvider {
    fn site_id(&self) -> &SiteId {
        &self.site
    }

    async fn search(
        &self,
        query: &SearchQuery,
        page: PageRequest,
    ) -> Result<PostPage, ProviderError> {
        self.searches
            .get(query)
            .and_then(|pages| pages.get(&page))
            .cloned()
            .unwrap_or_else(|| {
                Err(ProviderError::RequestFailed(
                    "no configured search response".into(),
                ))
            })
    }

    async fn suggest_tags(
        &self,
        prefix: &str,
        limit: NonZeroU32,
    ) -> Result<Vec<TagSuggestion>, ProviderError> {
        let response = self
            .suggestions
            .get(prefix)
            .and_then(|limits| limits.get(&limit))
            .ok_or_else(|| {
                ProviderError::RequestFailed("no configured suggestion response".into())
            })?;
        response
            .as_ref()
            .map(|tags| tags.iter().take(limit.get() as usize).cloned().collect())
            .map_err(Clone::clone)
    }
}
