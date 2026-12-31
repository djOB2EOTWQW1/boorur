use crate::RatingMappingError;
use booru_core::{Rating, SearchTagLimit, SiteCapabilities};
use std::num::NonZeroU32;

/// Access used by this provider session. Unknown is for an unclassified account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountAccess {
    Anonymous,
    Member,
    GoldOrAbove,
    Unknown,
}

/// Limits from Danbooru's help:users and help:api.
pub fn capabilities(access: AccountAccess) -> SiteCapabilities {
    let search_tag_limit = match access {
        AccountAccess::Anonymous => SearchTagLimit::Maximum(NonZeroU32::new(2).unwrap()),
        AccountAccess::Member => SearchTagLimit::Maximum(NonZeroU32::new(3).unwrap()),
        AccountAccess::GoldOrAbove => SearchTagLimit::Unlimited,
        AccountAccess::Unknown => SearchTagLimit::Unknown,
    };
    SiteCapabilities {
        search_tag_limit,
        max_page_size: NonZeroU32::new(200),
        max_suggestions: NonZeroU32::new(1000),
        ..SiteCapabilities::default()
    }
}

pub fn map_rating(code: &str) -> Result<Rating, RatingMappingError> {
    match code {
        "g" => Ok(Rating::General),
        "s" => Ok(Rating::Sensitive),
        "q" => Ok(Rating::Questionable),
        "e" => Ok(Rating::Explicit),
        _ => Err(RatingMappingError {
            site: "danbooru",
            code: code.to_owned(),
        }),
    }
}

mod request;
pub(super) mod response;
mod session;

use async_trait::async_trait;
use booru_core::{
    PageRequest, PostPage, Provider, ProviderError, SearchQuery, SiteId, TagSuggestion,
};
pub use session::{DanbooruSession, DanbooruTransport};

pub struct DanbooruProvider<T = DanbooruSession> {
    site: SiteId,
    transport: T,
    // None is an anonymous session. Authenticated sessions retain their own profile.
    profile: Option<SiteCapabilities>,
}

impl DanbooruProvider {
    pub fn new() -> Result<Self, ProviderError> {
        Ok(Self::with_transport(DanbooruSession::new(None)?))
    }

    /// Opens a new session and resolves its current capabilities before returning.
    pub async fn authenticated(login: String, api_key: String) -> Result<Self, ProviderError> {
        Self::authenticated_with_transport(DanbooruSession::new(Some((login, api_key)))?).await
    }
}

impl<T: DanbooruTransport> DanbooruProvider<T> {
    /// Creates an anonymous provider, including for offline response replay.
    pub fn with_transport(transport: T) -> Self {
        Self {
            site: SiteId::new("danbooru").unwrap(),
            transport,
            profile: None,
        }
    }

    pub async fn authenticated_with_transport(transport: T) -> Result<Self, ProviderError> {
        let profile = session::profile(&transport).await?;
        Ok(Self {
            profile: Some(profile),
            ..Self::with_transport(transport)
        })
    }

    /// Refresh after an account upgrade. Switching accounts opens a new provider.
    pub async fn refresh_profile(&mut self) -> Result<(), ProviderError> {
        if let Some(profile) = &mut self.profile {
            *profile = capabilities(AccountAccess::Unknown);
            *profile = session::profile(&self.transport).await?;
        }
        Ok(())
    }
}

#[async_trait]
impl<T: DanbooruTransport> Provider for DanbooruProvider<T> {
    fn site_id(&self) -> &SiteId {
        &self.site
    }

    fn capabilities(&self) -> SiteCapabilities {
        self.profile
            .unwrap_or_else(|| capabilities(AccountAccess::Anonymous))
    }

    async fn search(
        &self,
        query: &SearchQuery,
        page: PageRequest,
    ) -> Result<PostPage, ProviderError> {
        let Some(url) = request::search(query, page, self.capabilities())? else {
            return Ok(PostPage::default());
        };
        let bytes = crate::response::body(self.transport.get_response(url).await?).await?;
        response::posts(&self.site, &bytes, page.size)
    }

    async fn suggest_tags(
        &self,
        prefix: &str,
        limit: NonZeroU32,
    ) -> Result<Vec<TagSuggestion>, ProviderError> {
        self.capabilities().validate_suggestions(limit)?;
        let url = request::suggestions(prefix, limit);
        let bytes = crate::response::body(self.transport.get_response(url).await?).await?;
        response::suggestions(&bytes, prefix, limit)
    }
}
