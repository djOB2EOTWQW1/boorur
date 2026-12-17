use super::images::{Preview, samples};
use std::{
    collections::HashMap,
    hash::{BuildHasher, RandomState},
    io,
};
use tauri::http::{Method, Request, Response, header};

const LIMIT: usize = 16 * 1024 * 1024;
type Entry = (String, Vec<u8>);

#[derive(Default)]
pub struct Store(HashMap<String, Entry>);

impl Store {
    pub fn prepare(&mut self) -> io::Result<Vec<Preview>> {
        let mut remaining = LIMIT;
        let keys = RandomState::new();
        let mut entries = HashMap::new();
        let mut previews = Vec::new();
        for (i, (bytes, format, width)) in samples().enumerate() {
            remaining = remaining
                .checked_sub(bytes.len())
                .ok_or(io::ErrorKind::FileTooLarge)?;
            let id = format!("{:016x}", keys.hash_one(i));
            entries.insert(id.clone(), (format!("image/{format}"), bytes.to_vec()));
            previews.push(Preview { source: id, width });
        }
        self.0 = entries;
        Ok(previews)
    }

    fn lookup(&self, request: &Request<Vec<u8>>) -> Option<&Entry> {
        let uri = request.uri();
        if request.method() != Method::GET
            || uri.scheme_str() != Some("booru-preview")
            || uri.authority()?.as_str() != "localhost"
            || uri.query().is_some()
        {
            return None;
        }
        self.0.get(uri.path().strip_prefix('/')?)
    }

    pub fn response(&self, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
        let response = Response::builder().header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
        match self.lookup(request) {
            Some((mime, bytes)) => response
                .header(header::CONTENT_TYPE, mime)
                .body(bytes.clone()),
            None => response.status(404).body(Vec::new()),
        }
        .expect("generated image headers")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn valid_only_for_current_store() {
        let mut store = Store::default();
        let previews = store.prepare().unwrap();
        let request = |url: &str| Request::get(url).body(vec![]).unwrap();
        for (preview, (bytes, format, _)) in previews.iter().zip(samples()) {
            let response = store.response(&request(&format!(
                "booru-preview://localhost/{}",
                preview.source
            )));
            assert_eq!(
                response.headers()[header::CONTENT_TYPE],
                format!("image/{format}")
            );
            assert_eq!(response.body(), bytes);
        }
        let id = &previews[0].source;
        for path in [
            "localhost/missing",
            "localhost/../test",
            "localhost/%2e%2e/test",
            &format!("other/{id}"),
            &format!("localhost/{id}?x"),
        ] {
            assert_eq!(
                store
                    .response(&request(&format!("booru-preview://{path}")))
                    .status(),
                404
            );
        }
        let old = request(&format!("booru-preview://localhost/{id}"));
        let mut post = request(&format!("booru-preview://localhost/{id}"));
        *post.method_mut() = Method::POST;
        assert_eq!(store.response(&post).status(), 404);
        store.prepare().unwrap();
        assert_eq!(store.response(&old).status(), 404);
    }
}
