use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

use serde::{Deserialize, Serialize};

use crate::{AppPaths, MaintenanceError, config};

const LOCATIONS: &str = "locations.json";

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Locations {
    version: u32,
    pub data: PathBuf,
    pub cache: PathBuf,
    pub downloads: PathBuf,
}

impl Locations {
    pub fn load(defaults: &AppPaths) -> Result<Self, MaintenanceError> {
        let path = defaults.config_dir().join(LOCATIONS);
        let Some(bytes) = config::read_settings(&path)? else {
            return Ok(Self {
                version: 1,
                data: absolute(defaults.data_dir())?,
                cache: absolute(defaults.cache_dir())?,
                downloads: absolute(&defaults.downloads_dir())?,
            });
        };
        let locations: Self = serde_json::from_slice(&bytes)?;
        if locations.version != 1
            || [&locations.data, &locations.cache, &locations.downloads]
                .iter()
                .any(|path| !path.is_absolute())
        {
            return Err(MaintenanceError::InvalidLocations);
        }
        Ok(locations)
    }

    pub fn paths(&self, config: &Path) -> AppPaths {
        AppPaths::new(config, &self.data, &self.cache).with_downloads(&self.downloads)
    }

    pub fn save(&self, paths: &AppPaths) -> Result<(), MaintenanceError> {
        let path = paths.config_dir().join(LOCATIONS);
        let bytes = serde_json::to_vec_pretty(self)?;
        let mut file = tempfile::NamedTempFile::new_in(paths.config_dir())?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        file.persist(path).map_err(|error| error.error)?;
        Ok(())
    }
}

/// A shared lease spans the lifetime of stores created from the returned paths.
/// Acquire it before resolving the active locations.
pub fn open_profile(defaults: &AppPaths) -> Result<AppPaths, MaintenanceError> {
    let lease = Arc::new(lock(defaults, false)?);
    let locations = Locations::load(defaults)?;
    Ok(locations.paths(defaults.config_dir()).with_lease(lease))
}

pub(crate) fn lock(defaults: &AppPaths, exclusive: bool) -> Result<File, MaintenanceError> {
    fs::create_dir_all(defaults.config_dir())?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(defaults.config_dir().join(".profile.lock"))?;
    let result = if exclusive {
        file.try_lock()
    } else {
        file.try_lock_shared()
    };
    match result {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(MaintenanceError::Busy),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}

pub(crate) fn absolute(path: &Path) -> io::Result<PathBuf> {
    std::path::absolute(path)
}
