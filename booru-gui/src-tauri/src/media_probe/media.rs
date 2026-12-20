use std::io::Read;
use std::path::{Path, PathBuf};
use tauri::http::{Request, Response};

const MAX_ENCODED: u64 = 16 * 1024 * 1024;
const MAX_RGBA: u64 = 64 * 1024 * 1024;
pub const COUNT: u32 = 12;

pub fn fixture(root: &Path, kind: &str, index: u32) -> Result<PathBuf, &'static str> {
    let extension = match kind {
        "image" => "png",
        "video" => "webm",
        _ => return Err("unknown media type"),
    };
    if index >= COUNT {
        return Err("unknown media selection");
    }
    Ok(root.join(format!("{kind}-{index:02}.{extension}")))
}

pub fn read_image(path: &Path) -> Result<Vec<u8>, &'static str> {
    let file = std::fs::File::open(path).map_err(|_| "image unavailable")?;
    let mut bytes = Vec::new();
    file.take(MAX_ENCODED + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "image unavailable")?;
    Ok(bytes)
}

#[derive(Default)]
pub struct Images {
    current: Option<Image>,
}

struct Image {
    uri: String,
    tab: u32,
    bytes: Vec<u8>,
    rgba: u64,
}

impl Images {
    pub fn replace(&mut self, tab: u32, id: u32, bytes: Vec<u8>) -> Result<String, &'static str> {
        self.revoke();
        if bytes.len() as u64 > MAX_ENCODED
            || bytes.len() < 33
            || &bytes[..16] != b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"
        {
            return Err("unsupported image");
        }
        let width = u64::from(u32::from_be_bytes(bytes[16..20].try_into().unwrap()));
        let height = u64::from(u32::from_be_bytes(bytes[20..24].try_into().unwrap()));
        let rgba = width
            .checked_mul(height)
            .and_then(|pixels| pixels.checked_mul(4))
            .filter(|&size| size > 0 && size <= MAX_RGBA)
            .ok_or("image dimensions exceed budget")?;
        let mut key_bytes = [0; 16];
        getrandom::fill(&mut key_bytes).map_err(|_| "identifier unavailable")?;
        let key = u128::from_ne_bytes(key_bytes);
        let uri = format!("booru-probe://localhost/{tab}/{id}/{key:032x}");
        self.current = Some(Image {
            uri: uri.clone(),
            tab,
            bytes,
            rgba,
        });
        Ok(uri)
    }

    pub fn revoke(&mut self) {
        self.current = None;
    }

    pub fn stats(&self) -> (usize, u64) {
        self.current
            .as_ref()
            .map_or((0, 0), |image| (image.bytes.len(), image.rgba))
    }

    pub fn response(&self, window: &str, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
        let response = Response::builder()
            .header("Cache-Control", "no-store")
            .header("X-Content-Type-Options", "nosniff");
        if let Some(image) = &self.current
            && window == "main"
            && request.method() == "GET"
            && request
                .uri()
                .path()
                .starts_with(&format!("/{}/", image.tab))
            && request.uri().to_string() == image.uri
        {
            return response
                .header("Content-Type", "image/png")
                .body(image.bytes.clone())
                .unwrap();
        }
        response.status(404).body(Vec::new()).unwrap()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn sample() -> Vec<u8> {
        include_bytes!("../bench/images/b.png").to_vec()
    }

    fn request(uri: &str) -> Request<Vec<u8>> {
        Request::get(uri).body(Vec::new()).unwrap()
    }

    #[test]
    fn only_current_image_is_served_to_its_window() {
        let mut images = Images::default();
        let first = images.replace(1, 0, sample()).unwrap();
        let response = images.response("main", &request(&first));
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()["cache-control"], "no-store");
        assert_eq!(response.body(), &sample());
        assert_eq!(images.response("stranger", &request(&first)).status(), 404);
        assert_eq!(
            images
                .response("main", &request(&format!("{first}?x")))
                .status(),
            404
        );
        let second = images.replace(2, 0, sample()).unwrap();
        assert_ne!(first, second);
        assert_eq!(images.response("main", &request(&first)).status(), 404);
        images.revoke();
        assert_eq!(images.response("main", &request(&second)).status(), 404);
    }

    #[test]
    fn denied_replacement_revokes_previous_image() {
        let mut images = Images::default();
        let first = images.replace(1, 0, sample()).unwrap();
        let mut header = sample();
        header[16..20].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(images.replace(1, 1, header).is_err());
        assert_eq!(images.response("main", &request(&first)).status(), 404);
    }

    #[test]
    fn fixture_catalog_has_no_frontend_path() {
        assert_eq!(
            super::fixture(Path::new("/fixtures"), "image", 3).unwrap(),
            Path::new("/fixtures/image-03.png")
        );
        assert!(super::fixture(Path::new("/fixtures"), "../image", 0).is_err());
        assert!(super::fixture(Path::new("/fixtures"), "video", 12).is_err());
    }
}
