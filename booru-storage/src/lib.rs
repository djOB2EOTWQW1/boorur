//! Filesystem paths, user settings, and SQLite metadata for the application.

mod config;
mod db;
mod paths;
mod posts;

pub use config::{AppConfig, ConfigError};
pub use db::{MetadataStore, StorageError};
pub use paths::{AppPaths, ProjectDirsUnavailable};
