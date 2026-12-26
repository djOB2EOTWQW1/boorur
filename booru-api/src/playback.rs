//! Classify the actual response before choosing the larger video budget.
use booru_core::{OriginalBody, ViewerError, ViewerImage};
use std::io::Write;
pub enum Media<W> {
    Video(W),
    Image(ViewerImage),
}
pub async fn read<W: Write>(
    mut body: Box<dyn OriginalBody>,
    mut sink: W,
) -> Result<Media<W>, ViewerError> {
    let expected = body.content_length();
    let mime = body.content_type().map(str::to_owned);
    let mut bytes = Vec::new();
    let mut total = 0;
    let mut limit = 64 << 20;
    let mut video = None;
    if expected.is_some_and(|n| n > limit as u64) {
        return Err(ViewerError::TooLarge);
    }
    while let Some(part) = body.next_chunk().await? {
        if part.len() > limit - total {
            return Err(ViewerError::TooLarge);
        }
        total += part.len();
        if video.is_none() {
            let take = (12 - bytes.len()).min(part.len());
            bytes.extend_from_slice(&part[..take]);
            if bytes.len() < 12 {
                continue;
            }
            let movie = bytes.starts_with(b"\x1aE\xdf\xa3")
                || (&bytes[4..8] == b"ftyp"
                    && matches!(
                        &bytes[8..],
                        b"isom" | b"iso2" | b"mp41" | b"mp42" | b"avc1" | b"iso6"
                    ));
            if !movie {
                if !(bytes.starts_with(b"\xff\xd8")
                    || bytes.starts_with(b"\x89PNG")
                    || bytes.starts_with(b"GIF8")
                    || &bytes[8..] == b"WEBP")
                {
                    return Err(ViewerError::Invalid);
                }
                limit = 16 << 20;
                if total > limit {
                    return Err(ViewerError::TooLarge);
                }
                bytes.extend_from_slice(&part[take..]);
            } else {
                sink.write_all(&bytes)
                    .and_then(|_| sink.write_all(&part[take..]))
                    .map_err(|_| ViewerError::Invalid)?;
            }
            video = Some(movie);
        } else if video == Some(true) {
            sink.write_all(&part).map_err(|_| ViewerError::Invalid)?
        } else {
            bytes.extend_from_slice(&part)
        }
    }
    if expected.is_some_and(|n| n != total as u64) {
        return Err(ViewerError::Invalid);
    }
    match video {
        Some(true) => Ok(Media::Video(sink)),
        Some(false) => Ok(Media::Image(ViewerImage { bytes, mime })),
        None => Err(ViewerError::Invalid),
    }
}
