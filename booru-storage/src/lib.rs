//! Downloaded files, filesystem paths, user settings, SQLite metadata, and disk cache.

mod bookmark_exchange;
mod bookmark_media;
mod bookmarks;
pub use bookmark_media::BookmarkThumbnail;
pub use bookmarks::{BookmarkError, BookmarkFolder, BookmarkView};
mod cache;
mod config;
mod credentials;
mod db;
mod download;
mod files;
mod local_media;
pub use local_media::{LocalMediaEntry, LocalMediaFile, open_regular as open_local_media_file};
mod paths;
mod posts;

pub use booru_core::SavedFile;
pub use cache::{CacheKey, CachePolicy, CacheStore};
pub use config::{AppConfig, ConfigError};
pub use credentials::{CredentialError, SiteCredentials};
pub use db::{MetadataStore, StorageError};
pub use download::{DiskDownloadStore, local_download_date};
#[cfg(windows)]
pub use files::windows_file_identity;
pub use files::{FileStore, FileStoreError};
pub use paths::{AppPaths, ProjectDirsUnavailable};

mod thumbnails;
pub use thumbnails::DiskThumbnailCache;

mod preferences;
pub use preferences::personalization;
pub use preferences::{
    CacheSettings, Density, DownloadPreferences, GuiPreferences, HistoryPolicy, InterfaceScale,
    Language, PlaybackPreferences, PreferenceError, PreferenceSnapshot, PreferenceStore, Startup,
    StoredPanelPreviewQuality, Theme, ViewerMode, ViewerPreferences,
};

mod rules;
pub use rules::{RuleDocument, RuleStore, RulesError};
mod history;
pub use history::{History, RecentSearch};
mod session_state;
pub use session_state::SessionState;

mod backup;
mod maintenance;
mod profile;
pub use backup::restore_profile;
pub use maintenance::{DataClass, DataUsage, Maintenance, MaintenanceError, inventory};
pub use profile::open_profile;
