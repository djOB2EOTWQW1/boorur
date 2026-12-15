//! Downloaded files, filesystem paths, user settings, SQLite metadata, and disk cache.

mod cache;
mod config;
mod db;
mod files;
mod paths;
mod posts;

pub use cache::{CacheKey, CachePolicy, CacheStore};
pub use config::{AppConfig, ConfigError};
pub use db::{MetadataStore, StorageError};
pub use files::{FileStore, FileStoreError, SavedFile};
pub use paths::{AppPaths, ProjectDirsUnavailable};

mod thumbnails;
pub use thumbnails::DiskThumbnailCache;
