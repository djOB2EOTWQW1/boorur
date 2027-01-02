use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;
type Catalog = BTreeMap<String, (String, Vec<String>)>;
static ACTIONS: LazyLock<Catalog> =
    LazyLock::new(|| serde_json::from_str(include_str!("actions.json")).unwrap());

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub name: String,
    #[serde(deserialize_with = "read_bindings")]
    pub bindings: BTreeMap<String, Vec<String>>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Skin {
    pub name: String,
    pub colors: [String; 12],
    pub system: bool,
    pub size: u8,
    pub gap: u8,
    pub density: u8,
    pub scroll: u8,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Personalization {
    pub version: u8,
    pub profiles: Vec<Profile>,
    pub active: usize,
    pub themes: Vec<Skin>,
    pub selected: Option<usize>,
    #[serde(deserialize_with = "unique_map")]
    pub layout: BTreeMap<String, Vec<String>>,
}
impl Default for Personalization {
    fn default() -> Self {
        Self {
            version: 2,
            profiles: vec![Profile {
                name: "Default".into(),
                bindings: BTreeMap::new(),
            }],
            active: 0,
            themes: vec![],
            selected: None,
            layout: BTreeMap::new(),
        }
    }
}
fn valid_name(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 80 && !s.chars().any(char::is_control)
}
fn simultaneous(a: &str, b: &str) -> bool {
    a == b
        || a == "global"
        || b == "global"
        || matches!(
            (a, b),
            ("feed", "panel")
                | ("panel", "feed")
                | ("video", "viewer")
                | ("viewer", "video")
                | ("panel", "video")
                | ("video", "panel")
        )
}
fn valid_key(id: &str, key: &str) -> bool {
    let mut k = key;
    for m in ["Ctrl+", "Alt+", "Shift+", "Meta+"] {
        k = k.strip_prefix(m).unwrap_or(k);
    }
    if matches!(
        key,
        "Alt+F4" | "Alt+Tab" | "Alt+Shift+Tab" | "Ctrl+Alt+Delete"
    ) || (k == "+" && key.contains("Shift+"))
        || (id.starts_with("tags.")
            && k.chars().count() == 1
            && !["Ctrl+", "Alt+", "Meta+"].iter().any(|m| key.contains(m)))
    {
        return false;
    }
    if matches!(
        k,
        "Click" | "DoubleClick" | "RightClick" | "Drag" | "WheelUp" | "WheelDown"
    ) {
        return match id {
            "viewer.pan" => k == "Drag",
            "viewer.menu"
            | "feed.menu"
            | "tags.include"
            | "tags.exclude"
            | "tags.favorite"
            | "tags.openNow"
            | "tags.openBackground"
            | "feed.select" => matches!(k, "Click" | "RightClick"),
            "feed.view" | "panel.reset" => k == "DoubleClick",
            "feed.scaleUp" | "feed.scaleDown" | "viewer.previous" | "viewer.next"
            | "viewer.zoomIn" | "viewer.zoomOut" => k.starts_with("Wheel"),
            _ => false,
        };
    }
    if matches!(
        id,
        "viewer.pan"
            | "tags.include"
            | "tags.exclude"
            | "tags.favorite"
            | "tags.openNow"
            | "tags.openBackground"
            | "feed.select"
    ) {
        return false;
    }
    if key == "Alt" {
        return id == "menu.toggle";
    }
    matches!(
        k,
        "ArrowUp"
            | "ArrowDown"
            | "ArrowLeft"
            | "ArrowRight"
            | "Enter"
            | "Escape"
            | "Tab"
            | "Backspace"
            | "Home"
            | "End"
            | "Delete"
            | "PageUp"
            | "PageDown"
    ) || (k.chars().count() == 1 && !k.chars().any(|c| c.is_control() || c.is_ascii_uppercase()))
        || (1..=12).any(|n| k == format!("F{n}"))
}
impl Profile {
    pub fn valid(&self) -> bool {
        if !valid_name(&self.name) || self.bindings.keys().any(|k| !ACTIONS.contains_key(k)) {
            return false;
        }
        // The embedded viewer covers the toolbar, including Settings.
        if ["viewer.exit", "viewer.menu"]
            .iter()
            .all(|id| self.bindings.get(*id).is_some_and(Vec::is_empty))
        {
            return false;
        }
        let mut seen: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (id, (context, defaults)) in ACTIONS.iter() {
            let keys = self.bindings.get(id).unwrap_or(defaults);
            if keys.len() > 16 {
                return false;
            }
            for k in keys {
                let contexts = seen.entry(k).or_default();
                if !valid_key(id, k) || contexts.iter().any(|c| simultaneous(c, context)) {
                    return false;
                }
                contexts.push(context);
            }
        }
        true
    }
    pub fn keys(&self, context: &str) -> BTreeMap<String, String> {
        ACTIONS
            .iter()
            .filter(|(_, (c, _))| c == context)
            .flat_map(|(id, (_, d))| {
                self.bindings
                    .get(id)
                    .unwrap_or(d)
                    .iter()
                    .map(move |k| (k.clone(), id.clone()))
            })
            .collect()
    }
}
impl Skin {
    pub fn valid(&self) -> bool {
        if !valid_name(&self.name)
            || !(12..=20).contains(&self.size)
            || self.gap > 20
            || !(85..=120).contains(&self.density)
            || !(4..=12).contains(&self.scroll)
        {
            return false;
        }
        let mut lum = [0.05; 12];
        for (i, c) in self.colors.iter().enumerate() {
            if c.len() != 7 || !c.starts_with('#') || !c[1..].bytes().all(|b| b.is_ascii_hexdigit())
            {
                return false;
            }
            for (j, w) in [0.2126, 0.7152, 0.0722].iter().enumerate() {
                let v = f64::from(u8::from_str_radix(&c[1 + 2 * j..3 + 2 * j], 16).unwrap()) / 255.;
                lum[i] += w * if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                };
            }
        }
        lum[..3]
            .iter()
            .all(|bg| lum[3..].iter().all(|fg| fg.max(*bg) / fg.min(*bg) >= 4.5))
    }
}
fn read_bindings<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<String, Vec<String>>, D::Error> {
    let mut keys = unique_map(d)?;
    keys.remove("tab.private");
    keys.remove("tab.ordinary");
    Ok(keys)
}

impl Personalization {
    // Migrate once so later explicit removal of the media button is respected.
    pub(super) fn upgrade(&mut self) {
        if self.version != 1 {
            return;
        }
        self.version = 2;
        for (group, items) in &mut self.layout {
            items.retain(|id| id != "private" && id != "ordinary");
            if group != "toolbar" || items.iter().any(|id| id == "media") {
                continue;
            }
            let hidden = items.iter().position(|id| id == "hidden");
            let library = items.iter().position(|id| id == "library");
            let index = match (hidden, library) {
                (Some(a), Some(b)) => a.max(b),
                (Some(a), None) | (None, Some(a)) => a + 1,
                _ => items
                    .iter()
                    .position(|id| id == "search")
                    .unwrap_or(items.len()),
            };
            items.insert(index, "media".into());
        }
    }

    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }
    pub fn validate(&self) -> Result<(), serde_json::Error> {
        let mut names = BTreeSet::new();
        let mut themes = BTreeSet::new();
        let valid_layout = self.layout.iter().all(|(group, list)| {
            let allowed = match group.as_str() {
                "toolbar" => "settings hidden media library search",
                "post" => "download save bookmark",
                "sections" => "file edit view submit tabs bookmarks tools help",
                "file" | "edit" | "view" | "submit" | "tabs" | "bookmarks" | "tools" | "help" => {
                    concat!("new duplicate close reopen unload others sites ",
                            "masonry cells rows fullscreen search media downloads settings library shortcuts selectAll")
                }
                _ => return false,
            };
            let mut seen = BTreeSet::new();
            (group != "toolbar" || list.iter().any(|id| id == "settings"))
                && list.iter().all(|id| seen.insert(id) && allowed.split_whitespace().any(|s| s == id))
        });
        if self.version != 2
            || self.active >= self.profiles.len()
            || self.profiles.len() > 32
            || self.themes.len() > 32
            || self.selected.is_some_and(|s| s >= self.themes.len())
            || !self
                .profiles
                .iter()
                .all(|p| names.insert(&p.name) && p.valid())
            || !self
                .themes
                .iter()
                .all(|t| themes.insert(&t.name) && t.valid())
            || !valid_layout
        {
            return Err(serde::de::Error::custom("invalid personalization"));
        }
        Ok(())
    }
}

fn unique_map<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<String, Vec<String>>, D::Error> {
    struct Entries;
    impl<'de> serde::de::Visitor<'de> for Entries {
        type Value = BTreeMap<String, Vec<String>>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a map of unique identifiers")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> Result<Self::Value, M::Error> {
            let mut out = BTreeMap::new();
            while let Some((id, v)) = map.next_entry()? {
                if out.insert(id, v).is_some() {
                    return Err(serde::de::Error::custom("duplicate identifier"));
                }
            }
            Ok(out)
        }
    }
    d.deserialize_map(Entries)
}
