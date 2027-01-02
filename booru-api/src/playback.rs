//! Classify the response by signature before giving it to a decoder.
use booru_core::{MediaKind, OriginalBody, Post, ViewerError, ViewerImage};
use reqwest::Url;

// libmpv seek offsets and file lengths are signed 64-bit values.
const MAX_OFFSET: usize = i64::MAX as usize;
const IMAGE_LIMIT: usize = 16 << 20;

/// An extension is a playback hint. Confirmed metadata stays independent of it.
pub fn kind(post: &Post) -> Option<MediaKind> {
    post.media.kind.or_else(|| {
        let url = Url::parse(post.download_url().ok()?).ok()?;
        let (_, ext) = url.path().rsplit('/').next()?.rsplit_once('.')?;
        match ext.to_ascii_lowercase().as_str() {
            "mp4" | "webm" => Some(MediaKind::Video),
            "gif" => Some(MediaKind::Animation),
            _ => None,
        }
    })
}

pub enum Media {
    Video(Video),
    Image(ViewerImage),
}

pub struct Video {
    bytes: Vec<u8>,
    body: Box<dyn OriginalBody>,
    expected: Option<u64>,
}

impl Video {
    pub fn content_length(&self) -> Option<u64> {
        self.expected
    }

    pub async fn receive(
        self,
        push: impl FnMut(&[u8]) -> Result<(), ViewerError>,
    ) -> Result<(), ViewerError> {
        self.receive_paced(push, |_| std::future::ready(())).await
    }

    /// Allow a decoder to limit read-ahead without imposing a maximum file size.
    pub async fn receive_paced<F: Future<Output = ()>>(
        self,
        mut push: impl FnMut(&[u8]) -> Result<(), ViewerError>,
        mut wait: impl FnMut(usize) -> F,
    ) -> Result<(), ViewerError> {
        let Self {
            bytes,
            mut body,
            expected,
        } = self;
        let mut total = bytes.len();
        push(&bytes)?;
        loop {
            if expected != Some(total as u64) {
                wait(total).await;
            }
            let Some(part) = body.next_chunk().await? else {
                break;
            };
            total = checked_len(total, part.len(), MAX_OFFSET, expected)?;
            push(&part)?;
        }
        check_complete(total, expected)
    }
}

fn checked_len(
    total: usize,
    chunk: usize,
    limit: usize,
    expected: Option<u64>,
) -> Result<usize, ViewerError> {
    if chunk > limit - total {
        return Err(ViewerError::TooLarge);
    }
    let next = total + chunk;
    if expected.is_some_and(|n| n < next as u64) {
        return Err(ViewerError::Invalid);
    }
    Ok(next)
}

fn check_complete(total: usize, expected: Option<u64>) -> Result<(), ViewerError> {
    if expected.is_some_and(|n| n != total as u64) {
        Err(ViewerError::Invalid)
    } else {
        Ok(())
    }
}

pub async fn read(mut body: Box<dyn OriginalBody>) -> Result<Media, ViewerError> {
    let expected = body.content_length();
    let mime = body.content_type().map(str::to_owned);
    let mut bytes = Vec::new();
    if expected.is_some_and(|n| n > MAX_OFFSET as u64) {
        return Err(ViewerError::TooLarge);
    }
    while bytes.len() < 12 {
        let part = body.next_chunk().await?.ok_or(ViewerError::Invalid)?;
        checked_len(bytes.len(), part.len(), MAX_OFFSET, expected)?;
        bytes.extend_from_slice(&part);
    }
    if bytes.starts_with(b"\x1aE\xdf\xa3") || &bytes[4..8] == b"ftyp" {
        return Ok(Media::Video(Video {
            bytes,
            body,
            expected,
        }));
    }
    if bytes.len() > IMAGE_LIMIT || expected.is_some_and(|n| n > IMAGE_LIMIT as u64) {
        return Err(ViewerError::TooLarge);
    }
    if !(bytes.starts_with(b"\xff\xd8")
        || bytes.starts_with(b"\x89PNG")
        || bytes.starts_with(b"GIF8")
        || &bytes[8..12] == b"WEBP")
    {
        return Err(ViewerError::Invalid);
    }
    while let Some(part) = body.next_chunk().await? {
        checked_len(bytes.len(), part.len(), IMAGE_LIMIT, expected)?;
        bytes.extend_from_slice(&part);
    }
    check_complete(bytes.len(), expected)?;
    Ok(Media::Image(ViewerImage { bytes, mime }))
}
