//! Versioned GUI settings. Keep the 5.7 configuration as a read-only fallback.
use crate::{AppConfig, AppPaths, ConfigError, config::StoredRating};
use booru_core::{Rating, RatingSelection, SiteId};
use serde::de::{Error as _, MapAccess, Visitor, value::MapAccessDeserializer};
use serde::{Deserialize, Deserializer, Serialize};
use std::{collections::BTreeMap, fmt, fs, io};
use thiserror::Error;

const VERSION: u64 = 1;

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum PreferenceError {
    #[error("could not load inherited settings: {0}")]
    Legacy(#[from] ConfigError),
    #[error("could not access GUI preferences: {0}")]
    Io(#[from] io::Error),
    #[error("invalid GUI preferences: {0}")]
    Format(#[from] serde_json::Error),
    #[error("unsupported GUI preferences version {0}")]
    UnsupportedVersion(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    #[serde(rename = "en")]
    English,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Startup {
    FreshFeed,
    RestoreSession,
    Bookmarks,
    Empty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    A1,
    B1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Density {
    Medium,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryPolicy {
    Never,
    Session,
    Days7,
    Days30,
    Days90,
    Forever,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GuiPreferences {
    pub language: Language,
    #[serde(with = "site_key")]
    pub default_site: SiteId,
    pub startup: Startup,
    pub theme: Theme,
    pub density: Density,
    pub history: HistoryPolicy,
    pub welcome_completed: bool,
    #[serde(deserialize_with = "read_ratings")]
    ratings: BTreeMap<String, Vec<StoredRating>>,
}

impl Default for GuiPreferences {
    fn default() -> Self {
        Self {
            language: Language::English,
            default_site: SiteId::new("yande.re").unwrap(),
            startup: Startup::FreshFeed,
            theme: Theme::A1,
            density: Density::Medium,
            history: HistoryPolicy::Session,
            welcome_completed: false,
            ratings: BTreeMap::new(),
        }
    }
}

mod site_key {
    use super::*;
    pub fn serialize<S: serde::Serializer>(
        site: &SiteId,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(site.as_str())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<SiteId, D::Error> {
        SiteId::new(&String::deserialize(d)?).map_err(D::Error::custom)
    }
}

// A duplicate site could otherwise silently turn [] into a more permissive set.
fn read_ratings<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<String, Vec<StoredRating>>, D::Error> {
    struct Sites;
    impl<'de> Visitor<'de> for Sites {
        type Value = BTreeMap<String, Vec<StoredRating>>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a map from site identifiers to rating lists")
        }
        fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
            let mut sites = BTreeMap::new();
            while let Some((key, ratings)) = map.next_entry::<String, Vec<StoredRating>>()? {
                SiteId::new(&key).map_err(M::Error::custom)?;
                if sites.insert(key, ratings).is_some() {
                    return Err(M::Error::custom("duplicate site rating policy"));
                }
            }
            Ok(sites)
        }
    }
    d.deserialize_map(Sites)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreferenceSnapshot {
    pub revision: u64,
    pub preferences: GuiPreferences,
    inherited: RatingSelection,
}

impl PreferenceSnapshot {
    /// Resolve only for display or a query. Never persist the computed fallback.
    pub fn ratings(&self, site: &SiteId, supported: &[Rating]) -> RatingSelection {
        match self.preferences.ratings.get(site.as_str()) {
            Some(list) => {
                RatingSelection::Explicit(list.iter().map(|r| r.0).collect()).for_site(supported)
            }
            None => self.inherited.for_site(supported),
        }
    }
}

#[derive(Deserialize)]
struct Header {
    version: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    #[serde(rename = "version")]
    _version: u64,
    #[serde(deserialize_with = "preferences_object")]
    preferences: GuiPreferences,
}

// Reject positional arrays even when every field has a default.
fn preferences_object<'de, D: Deserializer<'de>>(d: D) -> Result<GuiPreferences, D::Error> {
    struct Object;
    impl<'de> Visitor<'de> for Object {
        type Value = GuiPreferences;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a GUI preferences object")
        }
        fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
            GuiPreferences::deserialize(MapAccessDeserializer::new(map))
        }
    }
    d.deserialize_map(Object)
}

fn read_gui(paths: &AppPaths) -> Result<GuiPreferences, PreferenceError> {
    let bytes = match fs::read(paths.gui_file()) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(GuiPreferences::default()),
        result => result?,
    };
    let Header { version } = serde_json::from_slice(&bytes)?;
    if version != VERSION {
        return Err(PreferenceError::UnsupportedVersion(version));
    }
    Ok(serde_json::from_slice::<Document>(&bytes)?.preferences)
}

pub struct PreferenceStore {
    current: PreferenceSnapshot,
}

impl PreferenceStore {
    /// Any read error prevents startup until the profile is explicitly repaired.
    pub fn open(paths: &AppPaths) -> Result<Self, PreferenceError> {
        let inherited = AppConfig::load(paths)?.ratings;
        let preferences = read_gui(paths)?;
        Ok(Self {
            current: PreferenceSnapshot {
                revision: 0,
                preferences,
                inherited,
            },
        })
    }

    pub fn snapshot(&self) -> PreferenceSnapshot {
        self.current.clone()
    }
}
