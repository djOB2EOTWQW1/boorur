//! Filesystem paths and user settings for the application.

mod config;
mod paths;

pub use config::{AppConfig, ConfigError};
pub use paths::{AppPaths, ProjectDirsUnavailable};
