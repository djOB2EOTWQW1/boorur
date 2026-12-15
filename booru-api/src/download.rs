use std::time::Duration;

use async_trait::async_trait;
use booru_core::{Original, OriginalBody, OriginalError, OriginalSource};
use reqwest::{Client, Response, StatusCode, Url};

/// Anonymous transport for original files on site and CDN hosts.
pub struct HttpOriginalSource {
    client: Client,
}

impl HttpOriginalSource {
    pub fn new() -> Result<Self, OriginalError> {
        let client = Client::builder()
            .user_agent(concat!("Booru-what/", env!("CARGO_PKG_VERSION")))
            .referer(false)
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(20))
            .build()
            .map_err(transport_error)?;
        Ok(Self { client })
    }
}

fn transport_error(error: reqwest::Error) -> OriginalError {
    OriginalError::Transport(error.without_url().to_string())
}

struct HttpBody(Response);

#[async_trait]
impl OriginalBody for HttpBody {
    async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, OriginalError> {
        Ok(self
            .0
            .chunk()
            .await
            .map_err(transport_error)?
            .map(|chunk| chunk.to_vec()))
    }
}

#[async_trait]
impl OriginalSource for HttpOriginalSource {
    async fn open(&self, url: &str) -> Result<Original, OriginalError> {
        let url = Url::parse(url).map_err(|_| OriginalError::InvalidUrl)?;
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(OriginalError::InvalidUrl);
        }
        let extension = url
            .path_segments()
            .and_then(|mut segments| segments.next_back())
            .and_then(|name| name.rsplit_once('.'))
            .filter(|(stem, _)| !stem.is_empty())
            .map(|(_, ext)| ext.to_owned());
        let response = self.client.get(url).send().await.map_err(transport_error)?;
        if response.status() != StatusCode::OK {
            return Err(OriginalError::HttpStatus(response.status().as_u16()));
        }
        Ok(Original {
            extension,
            body: Box::new(HttpBody(response)),
        })
    }
}
