//! Versioned GUI settings. Keep the 5.7 configuration as a read-only fallback.
pub mod personalization;
use crate::{AppConfig, AppPaths, ConfigError, config::StoredRating};
use booru_core::{
    DownloadOptions, DownloadPlanError, DownloadQuality, DownloadRoot, DownloadTemplate, Rating,
    RatingSelection, SiteId,
};
use personalization::Personalization;
use serde::de::{Error as _, IntoDeserializer, MapAccess, Visitor, value::MapAccessDeserializer};
use serde::{Deserialize, Deserializer, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt, io,
    path::{Path, PathBuf},
};
use thiserror::Error;
use tokio::sync::watch;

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
    #[error("preferences changed, reload before editing")]
    Conflict,
    #[error("preferences revision exhausted")]
    RevisionExhausted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    #[serde(rename = "en")]
    English,
    #[serde(rename = "ru")]
    Russian,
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
#[serde(try_from = "u16", into = "u16")]
pub enum InterfaceScale {
    Small = 75,
    Normal = 100,
    Large = 125,
    ExtraLarge = 150,
}

impl TryFrom<u16> for InterfaceScale {
    type Error = &'static str;

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        match value {
            75 => Ok(Self::Small),
            100 => Ok(Self::Normal),
            125 => Ok(Self::Large),
            150 => Ok(Self::ExtraLarge),
            _ => Err("unsupported interface scale"),
        }
    }
}

impl From<InterfaceScale> for u16 {
    fn from(value: InterfaceScale) -> Self {
        value as Self
    }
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

fn enum_string<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    T::deserialize(String::deserialize(d)?.into_deserializer())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "DownloadPreferenceDocument")]
pub struct DownloadPreferences {
    directory: Option<PathBuf>,
    #[serde(with = "StoredQuality")]
    quality: DownloadQuality,
    folders: Vec<String>,
    filename: String,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "DownloadQuality", rename_all = "snake_case")]
enum StoredQuality {
    Original,
    Sample,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct DownloadPreferenceDocument {
    directory: Option<PathBuf>,
    #[serde(with = "StoredQuality")]
    quality: DownloadQuality,
    folders: Vec<String>,
    filename: String,
}

impl Default for DownloadPreferenceDocument {
    fn default() -> Self {
        let defaults = DownloadPreferences::default();
        Self {
            directory: defaults.directory,
            quality: defaults.quality,
            folders: defaults.folders,
            filename: defaults.filename,
        }
    }
}

impl TryFrom<DownloadPreferenceDocument> for DownloadPreferences {
    type Error = DownloadPlanError;

    fn try_from(value: DownloadPreferenceDocument) -> Result<Self, Self::Error> {
        Self::new(
            value.directory,
            value.quality,
            value.folders,
            value.filename,
        )
    }
}

impl Default for DownloadPreferences {
    fn default() -> Self {
        Self {
            directory: None,
            quality: DownloadQuality::Original,
            folders: vec!["{site}".into()],
            filename: "{id}".into(),
        }
    }
}

impl DownloadPreferences {
    fn is_default(&self) -> bool {
        self == &Self::default()
    }

    pub fn new(
        directory: Option<PathBuf>,
        quality: DownloadQuality,
        folders: Vec<String>,
        filename: String,
    ) -> Result<Self, DownloadPlanError> {
        let result = Self {
            directory,
            quality,
            folders,
            filename,
        };
        if let Some(directory) = &result.directory {
            DownloadRoot::manual(directory.clone())?;
        }
        result.template()?;
        Ok(result)
    }

    pub fn directory(&self) -> Option<&Path> {
        self.directory.as_deref()
    }

    pub fn quality(&self) -> DownloadQuality {
        self.quality
    }

    pub fn folders(&self) -> &[String] {
        &self.folders
    }

    pub fn filename(&self) -> &str {
        &self.filename
    }

    /// A one-off root takes precedence over the stored and system directories.
    pub fn options(&self, one_off: Option<PathBuf>) -> Result<DownloadOptions, DownloadPlanError> {
        let root = match one_off.or_else(|| self.directory.clone()) {
            Some(directory) => DownloadRoot::manual(directory)?,
            None => AppPaths::pictures_download_root()?,
        };
        Ok(DownloadOptions {
            root,
            quality: self.quality,
            template: self.template()?,
        })
    }

    fn template(&self) -> Result<DownloadTemplate, DownloadPlanError> {
        let folders: Vec<_> = self.folders.iter().map(String::as_str).collect();
        DownloadTemplate::new(&folders, &self.filename)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GuiPreferences {
    #[serde(skip_serializing_if = "is_enabled")]
    pub suggestions: bool,
    #[serde(
        skip_serializing_if = "CacheSettings::is_default",
        deserialize_with = "settings_object"
    )]
    pub cache: CacheSettings,
    #[serde(
        deserialize_with = "settings_object",
        skip_serializing_if = "Personalization::is_default"
    )]
    pub personalization: Personalization,
    #[serde(deserialize_with = "enum_string")]
    pub language: Language,
    #[serde(with = "site_key")]
    pub default_site: SiteId,
    #[serde(deserialize_with = "enum_string")]
    pub startup: Startup,
    #[serde(deserialize_with = "enum_string")]
    pub theme: Theme,
    #[serde(deserialize_with = "enum_string")]
    pub density: Density,
    pub interface_scale: InterfaceScale,
    pub color_transitions: bool,
    pub reset_search: bool,
    pub reset_restart: bool,
    pub reset_site: bool,
    #[serde(deserialize_with = "enum_string")]
    pub history: HistoryPolicy,
    pub unload_minutes: Option<std::num::NonZeroU32>,
    pub unload_memory_bytes: Option<std::num::NonZeroU64>,
    pub welcome_completed: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bookmark_original: bool,
    #[serde(
        deserialize_with = "settings_object",
        skip_serializing_if = "ViewerPreferences::is_default"
    )]
    pub viewer: ViewerPreferences,
    #[serde(
        with = "StoredPanelPreviewQuality",
        skip_serializing_if = "default_panel_preview_quality"
    )]
    pub panel_preview_quality: booru_core::PanelPreviewQuality,
    #[serde(
        deserialize_with = "settings_object",
        skip_serializing_if = "PlaybackPreferences::is_default"
    )]
    pub playback: PlaybackPreferences,
    #[serde(
        deserialize_with = "settings_object",
        skip_serializing_if = "DownloadPreferences::is_default"
    )]
    pub downloads: DownloadPreferences,
    #[serde(deserialize_with = "read_ratings")]
    ratings: BTreeMap<String, Vec<StoredRating>>,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "booru_core::PanelPreviewQuality", rename_all = "snake_case")]
pub enum StoredPanelPreviewQuality {
    Thumbnail,
    Sample,
    Original,
}

fn default_panel_preview_quality(value: &booru_core::PanelPreviewQuality) -> bool {
    *value == booru_core::PanelPreviewQuality::default()
}

fn is_enabled(value: &bool) -> bool {
    *value
}
impl Default for GuiPreferences {
    fn default() -> Self {
        Self {
            cache: Default::default(),
            suggestions: true,
            personalization: Default::default(),
            language: Language::English,
            default_site: SiteId::new("yande.re").unwrap(),
            startup: Startup::FreshFeed,
            theme: Theme::A1,
            density: Density::Medium,
            interface_scale: InterfaceScale::Normal,
            color_transitions: true,
            reset_search: true,
            reset_restart: true,
            reset_site: true,
            history: HistoryPolicy::Session,
            unload_minutes: std::num::NonZeroU32::new(15),
            unload_memory_bytes: None,
            welcome_completed: false,
            bookmark_original: false,
            viewer: Default::default(),
            panel_preview_quality: Default::default(),
            playback: Default::default(),
            downloads: DownloadPreferences::default(),
            ratings: BTreeMap::new(),
        }
    }
}

impl GuiPreferences {
    pub fn unload_policy(&self) -> booru_core::UnloadPolicy {
        booru_core::UnloadPolicy {
            idle: self
                .unload_minutes
                .map(|v| std::time::Duration::from_secs(u64::from(v.get()) * 60)),
            memory_bytes: self.unload_memory_bytes.map(|v| v.get()),
        }
    }
    /// None restores inheritance. Some(empty) blocks all ratings on this site.
    pub fn set_ratings(&mut self, site: &SiteId, selected: Option<BTreeSet<Rating>>) {
        match selected {
            Some(set) => {
                self.ratings.insert(
                    site.as_str().to_owned(),
                    set.into_iter().map(StoredRating).collect(),
                );
            }
            None => {
                self.ratings.remove(site.as_str());
            }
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
    /// Portable settings only. Account, site, rating and onboarding state stay local.
    pub fn export(&self) -> Result<Vec<u8>, serde_json::Error> {
        #[derive(Serialize)]
        struct Export {
            version: u64,
            language: Language,
            theme: Theme,
            density: Density,
            startup: Startup,
            history_policy: HistoryPolicy,
        }
        let p = &self.preferences;
        serde_json::to_vec_pretty(&Export {
            version: 1,
            language: p.language,
            theme: p.theme,
            density: p.density,
            startup: p.startup,
            history_policy: p.history,
        })
    }

    pub fn has_ratings_override(&self, site: &SiteId) -> bool {
        self.preferences.ratings.contains_key(site.as_str())
    }

    /// Preserve the inherited Default mode separately from an explicit site set.
    pub fn uses_default_ratings(&self, site: &SiteId) -> bool {
        self.inherited == RatingSelection::Default
            && !self.preferences.ratings.contains_key(site.as_str())
    }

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

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u64,
    #[serde(deserialize_with = "settings_object")]
    preferences: GuiPreferences,
}

// Reject positional arrays even when every field has a default.
fn settings_object<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Object<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for Object<T> {
        type Value = T;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a GUI preferences object")
        }
        fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<T, M::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }
    d.deserialize_map(Object(std::marker::PhantomData))
}

fn read_gui(paths: &AppPaths) -> Result<GuiPreferences, PreferenceError> {
    let Some(bytes) = crate::config::read_settings(&paths.gui_file())? else {
        return Ok(GuiPreferences::default());
    };
    let Header { version } = serde_json::from_slice(&bytes)?;
    if version != VERSION {
        return Err(PreferenceError::UnsupportedVersion(version));
    }
    let mut p = serde_json::from_slice::<Document>(&bytes)?.preferences;
    p.personalization.upgrade();
    p.personalization.validate()?;
    Ok(p)
}

/// Share one store across windows. Revisions identify snapshots within this
/// process only. The on-disk schema version is independent of the revision.
pub struct PreferenceStore {
    paths: AppPaths,
    current: watch::Sender<PreferenceSnapshot>,
}

impl PreferenceStore {
    /// Any read error prevents startup until the profile is explicitly repaired.
    pub fn open(paths: &AppPaths) -> Result<Self, PreferenceError> {
        let inherited = AppConfig::load(paths)?.ratings;
        let preferences = read_gui(paths)?;
        Ok(Self {
            paths: paths.clone(),
            current: watch::Sender::new(PreferenceSnapshot {
                revision: 0,
                preferences,
                inherited,
            }),
        })
    }

    pub fn snapshot(&self) -> PreferenceSnapshot {
        self.current.borrow().clone()
    }

    /// Clone the value and drop the watch borrow before applying an edit.
    pub fn subscribe(&self) -> watch::Receiver<PreferenceSnapshot> {
        self.current.subscribe()
    }

    /// Reconcile both files after an external edit, keeping revisions monotonic.
    pub fn refresh(&mut self) -> Result<PreferenceSnapshot, PreferenceError> {
        let saved = read_gui(&self.paths)?;
        let inherited = AppConfig::load(&self.paths)?.ratings;
        let current = self.snapshot();
        if saved == current.preferences && inherited == current.inherited {
            return Ok(current);
        }
        let next = PreferenceSnapshot {
            revision: current
                .revision
                .checked_add(1)
                .ok_or(PreferenceError::RevisionExhausted)?,
            preferences: saved,
            inherited,
        };
        self.current.send_replace(next.clone());
        Ok(next)
    }

    /// Apply a typed edit under exclusive access. Recheck both input files
    /// before writing, without claiming to lock out other processes.
    pub fn apply(
        &mut self,
        expected_revision: u64,
        edit: impl FnOnce(&mut GuiPreferences),
    ) -> Result<PreferenceSnapshot, PreferenceError> {
        let mut next = self.snapshot();
        if expected_revision != next.revision {
            return Err(PreferenceError::Conflict);
        }
        next.revision = next
            .revision
            .checked_add(1)
            .ok_or(PreferenceError::RevisionExhausted)?;
        edit(&mut next.preferences);
        next.preferences.personalization.validate()?;
        let document = Document {
            version: VERSION,
            preferences: next.preferences.clone(),
        };
        let mut bytes = serde_json::to_vec_pretty(&document)?;
        bytes.push(b'\n');

        let inherited = AppConfig::load(&self.paths)?.ratings;
        let saved = read_gui(&self.paths)?;
        if inherited != next.inherited || saved != self.current.borrow().preferences {
            return Err(PreferenceError::Conflict);
        }
        crate::config::replace_settings(&self.paths, &self.paths.gui_file(), &bytes)?;
        self.current.send_replace(next.clone());
        Ok(next)
    }
}

/// Machine-local download overrides have no portable interpretation.
pub(crate) fn clear_backup_download_override(paths: &AppPaths) -> Result<(), PreferenceError> {
    if !paths.gui_file().is_file() {
        return Ok(());
    }
    let mut preferences = read_gui(paths)?;
    if preferences.downloads.directory.take().is_none() {
        return Ok(());
    }
    let document = Document {
        version: VERSION,
        preferences,
    };
    let mut bytes = serde_json::to_vec_pretty(&document)?;
    bytes.push(b'\n');
    crate::config::replace_settings(paths, &paths.gui_file(), &bytes)?;
    Ok(())
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewerMode {
    #[default]
    OnDemand,
    SampleFirst,
    Original,
}

impl From<ViewerMode> for booru_core::ViewerQuality {
    fn from(mode: ViewerMode) -> Self {
        match mode {
            ViewerMode::OnDemand => Self::OnDemand,
            ViewerMode::SampleFirst => Self::SampleFirst,
            ViewerMode::Original => Self::Original,
        }
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewerPreferences {
    #[serde(deserialize_with = "enum_string")]
    pub quality: ViewerMode,
    pub pin: bool,
    pub swap: bool,
}
impl ViewerPreferences {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PlaybackPreferences {
    /// Feed, panel, viewer.
    pub video: [bool; 3],
    pub animation: [bool; 3],
    pub external: bool,
    pub mute: bool,
    pub repeat: bool,
    pub remember: bool,
    pub minimize: bool,
    pub controls: bool,
    #[serde(deserialize_with = "volume")]
    pub volume: u8,
    #[serde(deserialize_with = "cache")]
    pub cache: u8,
}
fn volume<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let v = u8::deserialize(d)?;
    if v > 100 {
        return Err(serde::de::Error::custom("volume outside 0..100"));
    }
    Ok(v)
}
fn cache<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let v = u8::deserialize(d)?;
    if !(1..=8).contains(&v) {
        return Err(serde::de::Error::custom("cache outside 1..8"));
    }
    Ok(v)
}
impl Default for PlaybackPreferences {
    fn default() -> Self {
        Self {
            video: [false, true, true],
            animation: [false, true, true],
            external: false,
            mute: true,
            repeat: true,
            remember: true,
            minimize: true,
            controls: false,
            volume: 50,
            cache: 8,
        }
    }
}
impl PlaybackPreferences {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CacheSettings {
    pub mib: std::num::NonZeroU16,
    pub days: std::num::NonZeroU16,
}
impl Default for CacheSettings {
    fn default() -> Self {
        Self {
            mib: 256.try_into().unwrap(),
            days: 7.try_into().unwrap(),
        }
    }
}
impl CacheSettings {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub fn policy(self) -> crate::CachePolicy {
        crate::CachePolicy {
            max_bytes: u64::from(self.mib.get()) * 1048576,
            thumbnail_ttl: std::time::Duration::from_secs(u64::from(self.days.get()) * 86400),
        }
    }
}
