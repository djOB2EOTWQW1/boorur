//! One revocable, path-free URL per selected file. Read only the requested
//! part of a movie, checking the publication snapshot before and after I/O.
use super::dto::{Error, Result};
use booru_storage::LocalMediaFile;
use std::{
    io::{Read, Seek, SeekFrom},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tauri::http::{Method, Request, Response, header};

const VIDEO_CHUNK: u64 = 4 << 20;
const IMAGE_LIMIT: u64 = 16 << 20;

pub(super) struct Grant {
    pub key: String,
    pub(super) file: LocalMediaFile,
    mime: &'static str,
    pub(super) poster: bool,
    revoked: AtomicBool,
}

impl Grant {
    pub fn new(file: LocalMediaFile) -> Result<Self> {
        let mut handle = file.open_matching().map_err(|_| Error::FileChanged)?;
        let mut header = Vec::new();
        handle
            .by_ref()
            .take(8192)
            .read_to_end(&mut header)
            .map_err(|_| Error::FileChanged)?;
        let mime = infer::get(&header)
            .ok_or(Error::UnsupportedImage)?
            .mime_type();
        match mime {
            "video/mp4" | "video/webm" => (),
            "image/jpeg" | "image/png" | "image/gif" | "image/webp" | "image/avif" => {
                if file.size > IMAGE_LIMIT {
                    return Err(Error::PreviewCapacity);
                }
            }
            _ => return Err(Error::UnsupportedImage),
        }
        let mut nonce = [0; 16];
        getrandom::fill(&mut nonce).map_err(|_| Error::Unavailable)?;
        Ok(Self {
            key: format!("{:032x}", u128::from_be_bytes(nonce)),
            file,
            mime,
            poster: false,
            revoked: AtomicBool::new(false),
        })
    }

    pub fn video(&self) -> bool {
        self.mime.starts_with("video/")
    }
    pub fn revoke(&self) {
        self.revoked.store(true, Ordering::Release);
    }

    fn read(&self, start: u64, len: u64) -> Option<Vec<u8>> {
        if self.revoked.load(Ordering::Acquire) {
            return None;
        }
        let mut file = self.file.open_matching().ok()?;
        file.seek(SeekFrom::Start(start)).ok()?;
        let mut bytes = vec![0; len.try_into().ok()?];
        file.read_exact(&mut bytes).ok()?;
        if self.revoked.load(Ordering::Acquire) || !self.file.matches(&file).ok()? {
            return None;
        }
        Some(bytes)
    }
}

fn range(value: &str, size: u64) -> Option<(u64, u64)> {
    let (a, b) = value.strip_prefix("bytes=")?.split_once('-')?;
    let last = size.checked_sub(1)?;
    let start = if a.is_empty() {
        size.saturating_sub(b.parse().ok()?)
    } else {
        a.parse().ok()?
    };
    let end = if a.is_empty() || b.is_empty() {
        last
    } else {
        last.min(b.parse().ok()?)
    };
    (start <= end).then_some((start, end))
}

pub(super) fn respond(grant: Option<Arc<Grant>>, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let response = Response::builder()
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    let Some(grant) = grant else {
        return response.status(404).body(vec![]).unwrap();
    };
    #[cfg(target_os = "linux")]
    if grant.poster {
        let cancelled = || grant.revoked.load(Ordering::Acquire);
        let response = response.header(header::CONTENT_TYPE, "image/png");
        if request.method() == Method::HEAD {
            return response.body(vec![]).unwrap();
        }
        if !cancelled()
            && let Some(png) = crate::playback::poster(&grant.file, cancelled)
            && !cancelled()
            && grant.file.open_matching().is_ok()
        {
            return response.body(png).unwrap();
        }
        return response.status(404).body(vec![]).unwrap();
    }
    let size = grant.file.size;
    let head = request.method() == Method::HEAD;
    let mut response = response
        .header(header::CONTENT_TYPE, grant.mime)
        .header(header::ACCEPT_RANGES, "bytes");
    let requested = request.headers().get(header::RANGE);
    let (start, mut end) = if let Some(value) = requested {
        let Some(range) = value.to_str().ok().and_then(|v| range(v, size)) else {
            return response
                .status(416)
                .header(header::CONTENT_RANGE, format!("bytes */{size}"))
                .body(vec![])
                .unwrap();
        };
        range
    } else {
        (0, size - 1)
    };
    if grant.video() && !head {
        end = end.min(start.saturating_add(VIDEO_CHUNK - 1));
    }
    if requested.is_some() || end + 1 < size {
        response = response
            .status(206)
            .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"));
    }
    let len = end - start + 1;
    match grant.read(start, if head { 0 } else { len }) {
        Some(bytes) => response
            .header(header::CONTENT_LENGTH, len)
            .body(bytes)
            .unwrap(),
        None => Response::builder().status(404).body(vec![]).unwrap(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires libmpv"]
    fn local_video_poster_uses_verified_file_and_revocable_png() {
        use std::io::Write;
        let mut movie = tempfile::NamedTempFile::new().unwrap();
        movie
            .write_all(include_bytes!("samples/playback.webm"))
            .unwrap();
        let file = LocalMediaFile::capture(movie.path().into(), movie.as_file()).unwrap();
        let mut grant = Grant::new(file).unwrap();
        grant.poster = true;
        let grant = Arc::new(grant);
        let read = || {
            respond(
                Some(grant.clone()),
                &Request::get("/").body(vec![]).unwrap(),
            )
        };
        let reply = read();
        assert_eq!(reply.status(), 200);
        assert_eq!(reply.headers()[header::CONTENT_TYPE], "image/png");
        let image = image::load_from_memory(reply.body()).unwrap().to_rgb8();
        assert!(image.as_raw().iter().any(|&v| v > 32));
        grant.revoke();
        assert_eq!(read().status(), 404);
    }
    #[test]
    fn large_movie_supports_seeking_and_revocation() {
        let mut movie = tempfile::Builder::new().suffix(".webm").tempfile().unwrap();
        use std::io::Write;
        movie
            .write_all(include_bytes!("samples/playback.webm"))
            .unwrap();
        let size = (80 << 20) + 2;
        movie.as_file().set_len(size).unwrap();
        let file = LocalMediaFile::capture(movie.path().into(), movie.as_file()).unwrap();
        let grant = Arc::new(Grant::new(file).unwrap());
        let get = |value: &str| {
            respond(
                Some(grant.clone()),
                &Request::get("/")
                    .header(header::RANGE, value)
                    .body(vec![])
                    .unwrap(),
            )
        };
        assert_eq!(get("bytes=0-").body().len(), VIDEO_CHUNK as usize);
        assert_eq!(get("bytes=83886080-").body().len(), 2);
        assert_eq!(get("bytes=-12").body().len(), 12);
        assert_eq!(get("bytes=2-1").status(), 416);
        assert_eq!(get("bytes=999999999-").status(), 416);
        grant.revoke();
        assert_eq!(get("bytes=0-1").status(), 404);
    }
}
