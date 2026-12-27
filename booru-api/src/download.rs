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
            .user_agent(concat!("boorur/", env!("CARGO_PKG_VERSION")))
            .referer(false)
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(20))
            .build()
            .map_err(|_| OriginalError::Request)?;
        Ok(Self { client })
    }
}

fn transport_error(error: reqwest::Error) -> OriginalError {
    let interrupted =
        error.is_timeout() || error.is_request() || error.is_body() || error.is_decode();
    if interrupted {
        OriginalError::Transport(crate::error::transport_kind(&error))
    } else {
        OriginalError::Request
    }
}

struct HttpBody(Response);

#[async_trait]
impl OriginalBody for HttpBody {
    fn content_type(&self) -> Option<&str> {
        self.0
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .map(|v| {
                v.to_str()
                    .unwrap_or("")
                    .split(';')
                    .next()
                    .unwrap_or("")
                    .trim()
            })
    }
    fn content_length(&self) -> Option<u64> {
        self.0.content_length()
    }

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
        crate::count_request(true);
        let response = crate::media::get(&self.client, url)
            .send()
            .await
            .map_err(transport_error)?;
        if response.status() != StatusCode::OK {
            let status = response.status().as_u16();
            return Err(match crate::response::retry_after(&response) {
                Some(retry_after) => OriginalError::RetryAfter {
                    status,
                    retry_after,
                },
                None => OriginalError::HttpStatus(status),
            });
        }
        if crate::media::is_html(&response) {
            return Err(OriginalError::InvalidResponse(
                booru_core::ResponseIssue::Html,
            ));
        }
        Ok(Original {
            extension,
            body: Box::new(HttpBody(response)),
        })
    }
}
