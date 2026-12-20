use crate::AppPaths;
use booru_core::{Rating, RatingSelection};
use serde::de::{IntoDeserializer, MapAccess, Visitor, value::MapAccessDeserializer};
use serde::{Deserialize, Deserializer, Serialize};
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;
use thiserror::Error;

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum ConfigError {
    #[error("could not access configuration at {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("invalid configuration at {path}: {source}")]
    Format {
        path: PathBuf,
        source: serde_json::Error,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppConfig {
    pub ratings: RatingSelection,
}

impl AppConfig {
    /// Missing settings use domain defaults. Reading never creates application files.
    pub fn load(paths: &AppPaths) -> Result<Self, ConfigError> {
        let path = paths.config_file();
        let Some(bytes) = read_settings(&path).map_err(|source| ConfigError::Io {
            path: path.clone(),
            source,
        })?
        else {
            return Ok(Self::default());
        };
        serde_json::from_slice(&bytes).map_err(|source| ConfigError::Format { path, source })
    }

    /// Replace the configuration only after the new document has been written completely.
    pub fn save(&self, paths: &AppPaths) -> Result<(), ConfigError> {
        let path = paths.config_file();
        let ratings = match &self.ratings {
            RatingSelection::Default => None,
            RatingSelection::Explicit(set) => Some(set.iter().copied().map(StoredRating).collect()),
        };
        let mut bytes = serde_json::to_vec_pretty(&ConfigFields { ratings }).map_err(|source| {
            ConfigError::Format {
                path: path.clone(),
                source,
            }
        })?;
        bytes.push(b'\n');

        replace_settings(paths, &path, &bytes).map_err(|source| ConfigError::Io { path, source })
    }
}

/// A dangling symlink is an inaccessible profile, not a first launch.
pub(crate) fn read_settings(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => match fs::symlink_metadata(path) {
            Err(missing) if missing.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(other) => Err(other),
            Ok(_) => Err(error),
        },
        Err(error) => Err(error),
    }
}

pub(crate) fn replace_settings(paths: &AppPaths, path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(paths.config_dir())?;
    let mut temp = NamedTempFile::new_in(paths.config_dir())?;
    temp.write_all(bytes)?;
    temp.persist(path).map_err(|err| err.error)?;
    Ok(())
}

// Serde's derived struct decoder also accepts positional arrays. Settings are a JSON object.
impl<'de> Deserialize<'de> for AppConfig {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ConfigObject;

        impl<'de> Visitor<'de> for ConfigObject {
            type Value = AppConfig;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a configuration object")
            }

            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<AppConfig, M::Error> {
                let fields = ConfigFields::deserialize(MapAccessDeserializer::new(map))?;
                let ratings = match fields.ratings {
                    None => RatingSelection::Default,
                    Some(list) => {
                        RatingSelection::Explicit(list.into_iter().map(|r| r.0).collect())
                    }
                };
                Ok(AppConfig { ratings })
            }
        }

        deserializer.deserialize_map(ConfigObject)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigFields {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_ratings"
    )]
    ratings: Option<Vec<StoredRating>>,
}

// Only an absent field selects the default. An explicit JSON null is a format error.
fn present_ratings<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<StoredRating>>, D::Error> {
    Vec::deserialize(d).map(Some)
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StoredRating(
    #[serde(
        serialize_with = "RatingName::serialize",
        deserialize_with = "rating_string"
    )]
    pub(crate) Rating,
);

// Serde also accepts externally tagged objects for unit variants. Only a
// literal rating name may grant permission to display a post.
fn rating_string<'de, D: Deserializer<'de>>(d: D) -> Result<Rating, D::Error> {
    RatingName::deserialize(String::deserialize(d)?.into_deserializer())
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Rating", rename_all = "lowercase")]
enum RatingName {
    Safe,
    General,
    Sensitive,
    Questionable,
    Explicit,
}
