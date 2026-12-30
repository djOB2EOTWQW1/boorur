//! Viewer and playback request values shared by all bridge targets.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Item {
    pub(crate) group: u8,
    pub(crate) parent: String,
    pub(crate) label: String,
    pub(crate) action: String,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(crate) enabled: bool,
    pub(crate) reason: Option<String>,
}
impl Item {
    pub fn valid(&self) -> bool {
        self.reason
            .as_ref()
            .is_none_or(|s| s.len() < 256 && !s.contains('\0'))
            && !self.label.contains('\0')
            && !self.parent.contains('\0')
            && self.group < 4
            && self.parent.len() < 64
            && self.label.len() < 128
            && self.action.len() < 64
            && !self.action.contains(':')
    }
}
#[derive(serde::Deserialize)]
pub(crate) struct Menu {
    #[serde(default)]
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub revision: u32,
    pub(crate) items: Vec<Item>,
    pub(crate) text: Labels,
}
#[derive(serde::Deserialize)]
pub(crate) struct Labels {
    #[serde(default)]
    pub(crate) keys: std::collections::BTreeMap<String, String>,
    pub(crate) loading: String,
    pub(crate) failed: String,
    pub(crate) retry: String,
    pub(crate) details: String,
    pub(crate) original: String,
    pub(crate) decode: String,
    pub(crate) limit: String,
    pub(crate) missing: String,
    pub(crate) missing_libmpv: Option<String>,
    pub(crate) missing_external_mpv: Option<String>,
}
impl Menu {
    pub fn valid(&self) -> bool {
        let t = &self.text;
        t.keys.len() <= 48
            && t.keys.iter().all(|(k, v)| k.len() < 64 && v.len() < 64)
            && self.items.len() <= 48
            && self.items.iter().all(Item::valid)
            && [
                &t.loading,
                &t.failed,
                &t.retry,
                &t.details,
                &t.original,
                &t.decode,
                &t.limit,
                &t.missing,
            ]
            .into_iter()
            .chain(t.missing_libmpv.iter())
            .chain(t.missing_external_mpv.iter())
            .all(|s| s.len() < 256 && !s.contains('\0'))
    }
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Bounds {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub feed: bool,
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(crate) viewport: i32,
}
impl Bounds {
    pub fn valid(self) -> bool {
        (1..=32768).contains(&self.viewport)
            && (0..self.viewport).contains(&self.x)
            && (0..32768).contains(&self.y)
            && (1..=self.viewport - self.x).contains(&self.width)
            && (1..=32768 - self.y).contains(&self.height)
    }
}
