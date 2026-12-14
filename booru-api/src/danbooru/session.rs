use std::time::Duration;

use async_trait::async_trait;
use booru_core::{ProviderError, SearchTagLimit, SiteCapabilities};
use reqwest::{Client, Response, Url};
use serde::Deserialize;

use super::{AccountAccess, capabilities};

/// A transport represents a single session for profile, post and tag requests.
#[async_trait]
pub trait DanbooruTransport: Send + Sync {
    async fn get_response(&self, url: Url) -> Result<Response, ProviderError>;
}

pub struct DanbooruSession {
    client: Client,
    credentials: Option<(String, String)>,
}

impl DanbooruSession {
    pub(super) fn new(credentials: Option<(String, String)>) -> Result<Self, ProviderError> {
        let client = Client::builder()
            .user_agent(concat!("Booru-what/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| ProviderError::Transport(e.to_string()))?;
        Ok(Self {
            client,
            credentials,
        })
    }

    fn request(&self, url: Url) -> reqwest::RequestBuilder {
        let request = self.client.get(url);
        match &self.credentials {
            Some((login, key)) => request.basic_auth(login, Some(key)),
            None => request,
        }
    }
}

#[async_trait]
impl DanbooruTransport for DanbooruSession {
    async fn get_response(&self, url: Url) -> Result<Response, ProviderError> {
        self.request(url)
            .send()
            .await
            .map_err(|e| ProviderError::Transport(e.without_url().to_string()))
    }
}

pub(super) async fn profile(
    transport: &impl DanbooruTransport,
) -> Result<SiteCapabilities, ProviderError> {
    let url =
        Url::parse("https://danbooru.donmai.us/profile.json?only=level_string,tag_query_limit")
            .unwrap();
    let bytes = crate::response::body(transport.get_response(url).await?).await?;
    #[derive(Deserialize)]
    struct Profile {
        level_string: Option<String>,
        #[serde(flatten)]
        fields: serde_json::Map<String, serde_json::Value>,
    }
    let profile: Profile = serde_json::from_slice(&bytes)
        .map_err(|_| ProviderError::InvalidResponse("invalid Danbooru profile".into()))?;
    let access = match profile.level_string.as_deref() {
        Some("Member" | "Restricted") => AccountAccess::Member,
        Some(
            "Gold" | "Platinum" | "Builder" | "Contributor" | "Approver" | "Moderator" | "Admin"
            | "Superadmin",
        ) => AccountAccess::GoldOrAbove,
        _ => AccountAccess::Unknown,
    };
    let mut caps = capabilities(access);
    if access != AccountAccess::Unknown
        && let Some(limit) = profile.fields.get("tag_query_limit")
    {
        // Rails serializes the site's infinite limit as JSON null, including during promotions.
        caps.search_tag_limit = if limit.is_null() {
            SearchTagLimit::Unlimited
        } else {
            let maximum = limit
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .and_then(std::num::NonZeroU32::new)
                .ok_or_else(|| {
                    ProviderError::InvalidResponse("invalid profile tag_query_limit".into())
                })?;
            SearchTagLimit::Maximum(maximum)
        };
    }
    Ok(caps)
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::AUTHORIZATION;

    #[test]
    fn credentials_are_scoped_to_session_requests() {
        let url = Url::parse("https://danbooru.donmai.us/posts.json").unwrap();
        let anonymous = DanbooruSession::new(None).unwrap();
        assert!(
            !anonymous
                .request(url.clone())
                .build()
                .unwrap()
                .headers()
                .contains_key(AUTHORIZATION)
        );
        let session = DanbooruSession::new(Some(("test".into(), "key".into()))).unwrap();
        let request = session.request(url.clone()).build().unwrap();
        assert_eq!(request.url(), &url);
        assert_eq!(request.headers()[AUTHORIZATION], "Basic dGVzdDprZXk=");
        assert!(request.headers()[AUTHORIZATION].is_sensitive());
    }
}
