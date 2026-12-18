use std::time::Duration;

use async_trait::async_trait;
use booru_core::{MAX_THUMBNAIL_BYTES, ThumbnailError, ThumbnailSource};
use reqwest::{Client, StatusCode, Url};

/// Anonymous transport shared by preview requests to site and CDN hosts.
pub struct HttpThumbnailSource {
    client: Client,
}

impl HttpThumbnailSource {
    pub fn new() -> Result<Self, ThumbnailError> {
        let client = Client::builder()
            .user_agent(concat!("boorur/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(transport_error)?;
        Ok(Self { client })
    }
}

fn transport_error(error: reqwest::Error) -> ThumbnailError {
    ThumbnailError::Transport(error.without_url().to_string())
}

#[async_trait]
impl ThumbnailSource for HttpThumbnailSource {
    async fn fetch(&self, preview_url: &str) -> Result<Vec<u8>, ThumbnailError> {
        let url = Url::parse(preview_url)
            .map_err(|error| ThumbnailError::Transport(error.to_string()))?;
        if !url.username().is_empty() || url.password().is_some() {
            return Err(ThumbnailError::Transport(
                "credentials in preview URL".into(),
            ));
        }
        let mut response = crate::media::get(&self.client, url)
            .send()
            .await
            .map_err(transport_error)?;
        let status = response.status();
        if !status.is_success() || status == StatusCode::PARTIAL_CONTENT {
            return Err(ThumbnailError::HttpStatus(status.as_u16()));
        }
        if crate::media::is_html(&response) {
            return Err(ThumbnailError::Transport(
                "received HTML instead of media".into(),
            ));
        }
        if response
            .content_length()
            .is_some_and(|len| len > MAX_THUMBNAIL_BYTES as u64)
        {
            return Err(ThumbnailError::TooLarge);
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
            if chunk.len() > MAX_THUMBNAIL_BYTES - bytes.len() {
                return Err(ThumbnailError::TooLarge);
            }
            bytes.extend_from_slice(&chunk);
        }
        if bytes.is_empty() {
            return Err(ThumbnailError::Empty);
        }
        Ok(bytes)
    }
}
