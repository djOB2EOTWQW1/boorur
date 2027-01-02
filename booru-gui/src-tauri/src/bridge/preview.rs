use super::dto::{Card, CardState, Error, Result};
use booru_core::{
    PostId, ThumbnailCacheError, ThumbnailCard, ThumbnailState, visibility::VisiblePost,
};
use std::{collections::HashMap, sync::Arc};
use tauri::http::{Method, Request, Response, header};

// Selection identifiers are numeric triples, so this key cannot collide.
const SAMPLE: &str = "sample";
#[cfg(target_os = "windows")]
const PREVIEW_BASE: &str = "http://booru-preview.localhost";
#[cfg(not(target_os = "windows"))]
const PREVIEW_BASE: &str = "booru-preview://localhost";

fn preview_uri(key: &str) -> String {
    format!("{PREVIEW_BASE}/{key}")
}
const MAX_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_VISIBLE: usize = 128;

struct Entry {
    source: Arc<[u8]>,
    key: String,
    mime: &'static str,
    bytes: Arc<[u8]>,
}

#[derive(Default)]
pub struct Registry {
    tiles: HashMap<String, Arc<super::local_stream::Grant>>,
    local: Option<Arc<super::local_stream::Grant>>,
    generation: u64,
    focus: Option<String>,
    focus_version: u64,
    visible: HashMap<PostId, (String, Option<String>)>,
    entries: HashMap<String, Entry>,
    next_key: u64,
    failures: HashMap<String, crate::diagnostics::Entry>,
    panel_step: Option<booru_core::ViewerStep>,
    panel_decode: Option<tokio::sync::oneshot::Sender<bool>>,
}

impl Registry {
    pub fn release_tile(&mut self, key: &str) {
        if let Some(grant) = self.tiles.remove(key) {
            grant.revoke();
        }
    }

    pub fn local_tile(
        &mut self,
        mut grant: super::local_stream::Grant,
    ) -> Result<(String, String, bool)> {
        if self.tiles.len() >= 8 {
            return Err(Error::PreviewCapacity);
        }
        let key = grant.key.clone();
        let uri = preview_uri(&format!("media/{key}"));
        let video = grant.video();
        grant.poster = video && cfg!(target_os = "linux");
        self.tiles.insert(key.clone(), Arc::new(grant));
        Ok((key, uri, video))
    }

    pub fn clear_local(&mut self) {
        for (_, grant) in self.tiles.drain() {
            grant.revoke();
        }
        self.clear_view();
    }

    pub fn clear_view(&mut self) {
        if let Some(grant) = self.local.take() {
            grant.revoke();
        }
    }

    #[cfg(target_os = "linux")]
    pub fn local_movie(&self, key: &str) -> Result<booru_storage::LocalMediaFile> {
        self.local
            .as_ref()
            .filter(|grant| grant.video() && grant.key == key)
            .map(|grant| grant.file.clone())
            .ok_or(Error::Stale)
    }

    pub fn local_view(&mut self, grant: super::local_stream::Grant) -> (String, bool) {
        self.clear_view();
        let uri = preview_uri(&format!("media/{}", grant.key));
        let video = grant.video();
        self.local = Some(Arc::new(grant));
        (uri, video)
    }

    pub fn local_grant(
        &self,
        label: &str,
        request: &Request<Vec<u8>>,
    ) -> Option<Arc<super::local_stream::Grant>> {
        let uri = request.uri();
        if label != "main"
            || !matches!(*request.method(), Method::GET | Method::HEAD)
            || uri.scheme_str() != Some("booru-preview")
            || uri.authority()?.as_str() != "localhost"
            || uri.query().is_some()
        {
            return None;
        }
        let key = uri.path().strip_prefix("/media/")?;
        self.local
            .as_ref()
            .filter(|grant| grant.key == key)
            .or_else(|| self.tiles.get(key))
            .cloned()
    }

    pub fn contains(&self, key: &str) -> bool {
        self.visible.values().any(|(s, _)| s == key)
    }

    pub fn retry(&mut self, key: &str) {
        self.failures.remove(key);
        self.entries.remove(key);
    }
    pub fn clear_bookmark_focus(&mut self) {
        self.entries.remove("bookmark-focus");
        self.clear_bookmark_art();
    }

    pub fn bookmark_focus(&mut self, post: &str, data: Option<Vec<u8>>) -> Option<String> {
        self.clear_bookmark_focus();
        let data = data?;
        let tile = self
            .entries
            .get(&format!("book:{post}"))
            .filter(|entry| entry.source.as_ref() == data.as_slice())
            .map(|entry| (entry.source.clone(), entry.bytes.clone(), entry.mime));
        let key = if let Some((source, bytes, mime)) = tile {
            self.register_entry("bookmark-focus", source, bytes, mime)
        } else {
            self.register("bookmark-focus", &data.into())
        };
        key.ok().map(|key| preview_uri(&key))
    }
    pub fn clear_bookmark_art(&mut self) {
        self.entries.remove("bookmark-art");
    }

    pub fn bookmark_art(&mut self, data: Vec<u8>) -> Result<String> {
        self.register("bookmark-art", &data.into())
            .map(|key| preview_uri(&key))
    }

    pub fn clear_library(&mut self) {
        self.entries.retain(|k, _| !k.starts_with("book:"));
    }
    pub fn library(&mut self, images: Vec<(String, Option<Vec<u8>>)>) -> Vec<Option<String>> {
        self.clear_library();
        images
            .into_iter()
            .map(|(key, data)| {
                let bytes = data?;
                self.register(&format!("book:{key}"), &bytes.into())
                    .ok()
                    .map(|key| preview_uri(&key))
            })
            .collect()
    }
    // Replace the authorization set synchronously, before acknowledging a viewport change.
    pub fn replace<'a>(
        &mut self,
        posts: impl Iterator<Item = (&'a String, &'a VisiblePost)>,
    ) -> u64 {
        self.generation += 1;
        self.visible.clear();
        for (selection, selected) in posts {
            let post = selected.post();
            self.visible
                .entry(post.id.clone())
                .or_insert_with(|| (selection.clone(), post.preview_url().map(str::to_owned)));
        }
        if !self
            .visible
            .values()
            .any(|(s, _)| Some(s) == self.focus.as_ref())
        {
            self.select(None);
        }
        self.failures
            .retain(|key, _| self.visible.values().any(|(s, _)| s == key));
        self.entries.retain(|selection, _| {
            selection.starts_with("book:")
                || selection == "bookmark-focus"
                || selection == "bookmark-art"
                || selection == SAMPLE
                || self.visible.values().any(|(s, _)| s == selection)
        });
        self.generation
    }

    pub fn select(&mut self, focus: Option<String>) -> Option<u64> {
        if self.focus == focus {
            return None;
        }
        self.focus = focus;
        Some(self.reset_panel())
    }

    pub fn reset_panel(&mut self) -> u64 {
        self.focus_version += 1;
        self.entries.remove(SAMPLE);
        self.panel_step = None;
        self.panel_decode = None;
        self.focus_version
    }

    pub fn panel_current(&self, version: u64) -> bool {
        self.focus_version == version && self.focus.is_some()
    }

    #[cfg(target_os = "linux")]
    pub fn cached(&self, key: &str, sample: bool) -> Option<Arc<[u8]>> {
        if sample
            && (self.focus.as_deref() != Some(key)
                || self.panel_step != Some(booru_core::ViewerStep::Sample))
        {
            return None;
        }
        self.entries
            .get(if sample { SAMPLE } else { key })
            .map(|e| e.source.clone())
    }
    pub fn panel_image(
        &mut self,
        step: booru_core::ViewerStep,
        bytes: Arc<[u8]>,
    ) -> Result<(String, tokio::sync::oneshot::Receiver<bool>)> {
        let uri = preview_uri(&self.register(SAMPLE, &bytes)?);
        let (send, receive) = tokio::sync::oneshot::channel();
        self.panel_step = Some(step);
        self.panel_decode = Some(send);
        Ok((uri, receive))
    }

    pub fn panel_decoded(&mut self, uri: &str, success: bool) {
        let Some(entry) = self.entries.get(SAMPLE) else {
            return;
        };
        if uri != preview_uri(&entry.key) {
            return;
        }
        if let Some(send) = self.panel_decode.take() {
            if !success {
                self.entries.remove(SAMPLE);
                self.panel_step = None;
            }
            let _ = send.send(success);
        }
    }

    fn register(&mut self, selection: &str, bytes: &Arc<[u8]>) -> Result<String> {
        if bytes.len() > 8 * 1024 * 1024 {
            return Err(Error::PreviewCapacity);
        }
        if let Some(entry) = self.entries.get(selection)
            && Arc::ptr_eq(&entry.source, bytes)
        {
            return Ok(entry.key.clone());
        }
        let source = bytes.clone();
        #[cfg(target_os = "linux")]
        let still: Arc<[u8]>;
        #[cfg(target_os = "linux")]
        let bytes = if crate::playback::animation::candidate(bytes) {
            still = crate::playback::animation::poster(bytes)
                .ok_or(Error::UnsupportedImage)?
                .into();
            if still.len() > 8 << 20 {
                return Err(Error::PreviewCapacity);
            }
            &still
        } else {
            bytes
        };
        self.entries.remove(selection);
        let mime = infer::get(bytes)
            .map(|t| t.mime_type())
            .filter(|m| matches!(*m, "image/jpeg" | "image/png" | "image/webp" | "image/gif"))
            .ok_or(Error::UnsupportedImage)?;
        self.register_entry(selection, source, bytes.clone(), mime)
    }

    fn register_entry(
        &mut self,
        selection: &str,
        source: Arc<[u8]>,
        bytes: Arc<[u8]>,
        mime: &'static str,
    ) -> Result<String> {
        let cost = |source: &Arc<[u8]>, bytes: &Arc<[u8]>| {
            bytes.len()
                + if Arc::ptr_eq(source, bytes) {
                    0
                } else {
                    source.len()
                }
        };
        // A focused bookmark can share the tile's allocation, but has its own
        // revocable URI. Charge the allocation to the focus once the tile leaves.
        let shares_tile = |source: &Arc<[u8]>, bytes: &Arc<[u8]>| {
            self.entries.iter().any(|(key, entry)| {
                key.starts_with("book:")
                    && Arc::ptr_eq(&entry.source, source)
                    && Arc::ptr_eq(&entry.bytes, bytes)
            })
        };
        let used: usize = self
            .entries
            .iter()
            .filter(|(key, entry)| {
                *key != "bookmark-focus" || !shares_tile(&entry.source, &entry.bytes)
            })
            .map(|(_, entry)| cost(&entry.source, &entry.bytes))
            .sum();
        let added = if selection == "bookmark-focus" && shares_tile(&source, &bytes) {
            0
        } else {
            cost(&source, &bytes)
        };
        if self.entries.len() >= MAX_VISIBLE || added > MAX_BYTES - used {
            return Err(Error::PreviewCapacity);
        }
        let mut nonce = [0u8; 16];
        getrandom::fill(&mut nonce).map_err(|_| Error::Unavailable)?;
        self.next_key += 1;
        let key = format!("{:032x}-{:x}", u128::from_be_bytes(nonce), self.next_key);
        self.entries.insert(
            selection.to_owned(),
            Entry {
                key: key.clone(),
                source,
                mime,
                bytes,
            },
        );
        Ok(key)
    }

    pub fn snapshot(&mut self, generation: u64, cards: Vec<ThumbnailCard>) -> Option<Vec<Card>> {
        // An aborted Tokio task may already be executing its last callback.
        if self.generation != generation {
            return None;
        }
        let mut result = Vec::new();
        for card in cards {
            let Some((selection, url)) = self.visible.get(&card.post) else {
                continue;
            };
            if *url != card.preview_url {
                continue;
            }
            let selection = selection.clone();
            if !matches!(card.state, ThumbnailState::Failed(_)) {
                self.failures.remove(&selection);
            }
            let state = match card.state {
                ThumbnailState::Queued => CardState::Queued,
                ThumbnailState::Loading => CardState::Loading,
                ThumbnailState::MissingPreview => CardState::MissingPreview,
                ThumbnailState::Failed(e) => {
                    let details = Box::new(
                        self.failures
                            .entry(selection.clone())
                            .or_insert_with(|| crate::diagnostics::record(e.diagnostic()))
                            .clone(),
                    );
                    CardState::Failed {
                        error: if matches!(e, booru_core::ThumbnailError::Transport(_)) {
                            Error::Transport { details }
                        } else {
                            Error::ThumbnailFailed { details }
                        },
                    }
                }
                ThumbnailState::Ready(bytes) => match self.register(&selection, &bytes) {
                    Ok(key) => CardState::Ready {
                        uri: preview_uri(&key),
                    },
                    Err(error) => CardState::Failed { error },
                },
            };
            result.push(Card {
                selection,
                post: (&card.post).into(),
                state,
                cache_errors: card
                    .cache_errors
                    .iter()
                    .map(|e| match e {
                        ThumbnailCacheError::Read(_) => "read",
                        ThumbnailCacheError::Write(_) => "write",
                    })
                    .collect(),
            });
        }
        Some(result)
    }

    fn lookup(&self, label: &str, request: &Request<Vec<u8>>) -> Option<&Entry> {
        let uri = request.uri();
        if label != "main"
            || request.method() != Method::GET
            || uri.scheme_str() != Some("booru-preview")
            || uri.authority()?.as_str() != "localhost"
            || uri.query().is_some()
        {
            return None;
        }
        let key = uri.path().strip_prefix('/')?;
        self.entries.values().find(|entry| entry.key == key)
    }

    pub fn response(&self, label: &str, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
        let response = Response::builder()
            .header(header::CACHE_CONTROL, "no-store")
            .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
        match self.lookup(label, request) {
            Some(e) => response
                .header(header::CONTENT_TYPE, e.mime)
                .body(e.bytes.to_vec()),
            None => response.status(404).body(Vec::new()),
        }
        .expect("fixed response headers")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const PNG: &[u8] = include_bytes!("../../icons/icon.png");

    #[test]
    fn focused_bookmark_keeps_its_own_uri_with_a_full_byte_budget() {
        let mut registry = Registry::default();
        let mut bytes = PNG.to_vec();
        bytes.resize(MAX_BYTES / 2, 0);
        let tiles = registry.library(vec![
            ("danbooru:1".into(), Some(bytes.clone())),
            ("danbooru:2".into(), Some(bytes.clone())),
        ]);
        assert!(tiles.iter().all(Option::is_some));
        let focus = registry.bookmark_focus("danbooru:1", Some(bytes)).unwrap();
        assert_ne!(Some(&focus), tiles[0].as_ref());
        registry.library(Vec::new());
        let key = focus.rsplit_once('/').unwrap().1;
        let request = Request::get(format!("booru-preview://localhost/{key}"))
            .body(Vec::new())
            .unwrap();
        assert_eq!(registry.response("main", &request).status(), 200);
        registry.clear_bookmark_focus();
        assert_eq!(registry.response("main", &request).status(), 404);
    }

    #[test]
    fn restricts_requests_and_never_recycles_keys() {
        let mut store = Registry::default();
        let data = Arc::from(PNG);
        let key = store.register("a", &data).unwrap();
        assert_eq!(store.register("a", &data).unwrap(), key);
        let uri = format!("booru-preview://localhost/{key}");
        let get = |url: &str| Request::get(url).body(vec![]).unwrap();
        let ok = store.response("main", &get(&uri));
        assert_eq!(ok.body(), PNG);
        assert_eq!(ok.headers()[header::CONTENT_TYPE], "image/png");
        assert_eq!(ok.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(ok.headers()[header::CACHE_CONTROL], "no-store");
        let denied = |res: Response<Vec<u8>>| {
            assert_eq!(res.status(), 404);
            assert!(res.body().is_empty());
            assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
        };
        for url in [
            format!("{uri}?x"),
            format!("{uri}/"),
            uri.replace("localhost", "localhost:8"),
            uri.replace("localhost", "outside"),
            uri.replace("booru-preview", "https"),
            uri.replace(&key, &format!("../{key}")),
            uri.replace(&key, &format!("%2e%2e/{key}")),
        ] {
            denied(store.response("main", &get(&url)));
        }
        denied(store.response("other", &get(&uri)));
        denied(store.response("main", &Request::post(&uri).body(vec![]).unwrap()));
        store.replace(std::iter::empty());
        denied(store.response("main", &get(&uri)));
        assert_ne!(key, store.register("a", &data).unwrap());
    }

    #[test]
    fn rejects_active_content_and_bounds_entries_and_payload() {
        let mut store = Registry::default();
        assert!(matches!(
            store.register("x", &Arc::from(b"<svg></svg>".as_slice())),
            Err(Error::UnsupportedImage)
        ));
        let data = Arc::from(PNG);
        for i in 0..MAX_VISIBLE {
            store.register(&i.to_string(), &data).unwrap();
        }
        assert!(matches!(
            store.register("x", &data),
            Err(Error::PreviewCapacity)
        ));
        store.replace(std::iter::empty());
        let mut large = PNG.to_vec();
        large.resize(MAX_BYTES / 2 + 1, 0);
        assert!(matches!(
            store.register("oversize", &Arc::from(large.clone())),
            Err(Error::PreviewCapacity)
        ));
        large.resize(MAX_BYTES / 2, 0);
        let large = Arc::from(large);
        store.register("a", &large).unwrap();
        store.register("b", &large).unwrap();
        assert!(matches!(
            store.register("c", &data),
            Err(Error::PreviewCapacity)
        ));
    }
}
#[cfg(target_os = "linux")]
#[test]
fn animation_poster_does_not_replace_the_viewer_source() {
    let mut registry = Registry::default();
    let bytes: Arc<[u8]> = include_bytes!("samples/playback.gif").as_slice().into();
    let key = registry.register("1", &bytes).unwrap();
    assert_eq!(registry.register("1", &bytes).unwrap(), key);
    assert_eq!(registry.cached("1", false).unwrap(), bytes);
    assert_eq!(registry.entries["1"].mime, "image/png");
}
#[cfg(target_os = "linux")]
#[test]
fn animation_and_poster_share_the_registry_budget() {
    let mut registry = Registry::default();
    let mut bytes = include_bytes!("samples/playback.gif").to_vec();
    bytes.resize(8 << 20, 0);
    registry.register("1", &bytes.clone().into()).unwrap();
    assert!(registry.register("2", &bytes.into()).is_err());
}
#[test]
fn repeated_snapshots_preserve_failure_time() {
    let mut store = Registry::default();
    let post = PostId {
        site: booru_core::SiteId::new("danbooru").unwrap(),
        number: 1,
    };
    store
        .visible
        .insert(post.clone(), ("tile".into(), Some("fixture".into())));
    let card = ThumbnailCard {
        post,
        preview_url: Some("fixture".into()),
        state: ThumbnailState::Failed(booru_core::ThumbnailError::HttpStatus(503)),
        cache_errors: vec![],
    };
    let first = serde_json::to_value(store.snapshot(0, vec![card.clone()])).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    assert_eq!(
        first,
        serde_json::to_value(store.snapshot(0, vec![card])).unwrap()
    );
}
