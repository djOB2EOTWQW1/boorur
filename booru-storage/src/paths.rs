use booru_core::{DownloadPlanError, DownloadRoot};
use directories::{ProjectDirs, UserDirs};
use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::Arc,
};
use thiserror::Error;

#[derive(Debug, Error)]
#[error("could not determine system directories for boorur")]
pub struct ProjectDirsUnavailable;

#[derive(Debug, Clone)]
pub struct AppPaths {
    config_dir: PathBuf,
    data_dir: PathBuf,
    cache_dir: PathBuf,
    downloads_dir: PathBuf,
    pub(crate) lease: Option<Arc<File>>,
}

impl AppPaths {
    /// Resolve platform defaults without accessing or creating application files.
    pub fn discover() -> Result<Self, ProjectDirsUnavailable> {
        let dirs = ProjectDirs::from("", "", "boorur").ok_or(ProjectDirsUnavailable)?;
        Ok(Self::new(
            dirs.config_dir(),
            dirs.data_local_dir(),
            dirs.cache_dir(),
        ))
    }

    /// Use explicit application directories (including the application name, if desired).
    pub fn new(
        config_dir: impl Into<PathBuf>,
        data_dir: impl Into<PathBuf>,
        cache_dir: impl Into<PathBuf>,
    ) -> Self {
        let data_dir = data_dir.into();
        Self {
            config_dir: config_dir.into(),
            downloads_dir: data_dir.join("downloads"),
            data_dir,
            cache_dir: cache_dir.into(),
            lease: None,
        }
    }

    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.json")
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn rules_file(&self) -> PathBuf {
        self.config_dir.join("rules.json")
    }

    pub fn gui_file(&self) -> PathBuf {
        self.config_dir.join("gui.json")
    }

    pub fn window_state_file(&self) -> PathBuf {
        self.config_dir.join("window-state.json")
    }

    pub fn session_file(&self) -> PathBuf {
        self.data_dir.join("session.json")
    }

    pub fn history_file(&self) -> PathBuf {
        self.data_dir.join("history.sqlite3")
    }

    pub fn metadata_file(&self) -> PathBuf {
        self.data_dir.join("metadata.sqlite3")
    }

    /// Discover a user-facing download root without creating any directories.
    pub fn pictures_download_root() -> Result<DownloadRoot, DownloadPlanError> {
        let dirs = UserDirs::new().ok_or(DownloadPlanError::DirectoryRequired)?;
        let pictures = dirs
            .picture_dir()
            .ok_or(DownloadPlanError::DirectoryRequired)?;
        DownloadRoot::pictures(pictures.to_owned())
    }

    pub fn downloads_dir(&self) -> PathBuf {
        self.downloads_dir.clone()
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    pub fn cache_file(&self) -> PathBuf {
        self.cache_dir.join("cache.sqlite3")
    }
}

impl PartialEq for AppPaths {
    fn eq(&self, other: &Self) -> bool {
        self.config_dir == other.config_dir
            && self.data_dir == other.data_dir
            && self.cache_dir == other.cache_dir
            && self.downloads_dir == other.downloads_dir
    }
}

impl Eq for AppPaths {}

impl AppPaths {
    pub(crate) fn with_downloads(mut self, directory: &Path) -> Self {
        self.downloads_dir = directory.into();
        self
    }

    pub(crate) fn with_lease(mut self, lease: Arc<File>) -> Self {
        self.lease = Some(lease);
        self
    }
}
