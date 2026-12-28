use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    AppConfig, AppPaths, Maintenance, MaintenanceError, PreferenceStore, RuleStore,
    history::backup_favorites,
    maintenance::{
        Stage, copy_file, copy_optional, copy_tree, entry, new_destination, read_database,
        settings_files, snapshot, tree_files, validate_database,
    },
    preferences::clear_backup_download_override,
};

const MANIFEST: &str = "manifest.json";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    files: Vec<BackupFile>,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct BackupFile {
    path: PathBuf,
    bytes: u64,
    sha256: [u8; 32],
}

fn profile_at(root: &Path) -> AppPaths {
    AppPaths::new(root.join("config"), root.join("data"), root.join("cache"))
}

impl Maintenance {
    /// Write a portable library backup into a new directory.
    pub fn backup(&self, destination: &Path) -> Result<(), MaintenanceError> {
        let destination = self.destination(destination)?;
        let stage = Stage::new(&destination)?;
        let contents = stage.contents();
        let source = self.paths();
        let output = profile_at(&contents);
        fs::create_dir(output.config_dir())?;
        fs::create_dir(output.data_dir())?;
        for (source, target) in settings_files(&source).iter().zip(settings_files(&output)) {
            copy_optional(source, &target)?;
        }
        clear_backup_download_override(&output)?;
        copy_portable_metadata(&source, &output)?;
        backup_favorites(&source, &output)?;
        copy_tree(&source.downloads_dir(), &output.downloads_dir())?;

        validate_profile(&output)?;
        let manifest = Manifest {
            version: 1,
            files: index(&contents)?,
        };
        let manifest_file = contents.join(MANIFEST);
        let mut file = fs::File::create(manifest_file)?;
        file.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
        file.sync_all()?;
        drop(file);
        stage.publish(&destination)?;
        Ok(())
    }
}

/// Restore into a new standalone profile. The source copy and other profiles
/// are left intact if validation or writing fails.
pub fn restore_profile(backup: &Path, destination: &Path) -> Result<AppPaths, MaintenanceError> {
    let destination = new_destination(destination, [backup])?;
    let manifest = read_manifest(backup)?;
    let source = profile_at(backup);
    validate_profile(&source)?;

    let stage = Stage::new(&destination)?;
    let contents = stage.contents();
    let output = profile_at(&contents);
    fs::create_dir(output.config_dir())?;
    fs::create_dir(output.data_dir())?;
    for (source, target) in settings_files(&source).iter().zip(settings_files(&output)) {
        copy_optional(source, &target)?;
    }
    for (source, target) in [
        (source.metadata_file(), output.metadata_file()),
        (source.history_file(), output.history_file()),
    ] {
        copy_optional(&source, &target)?;
    }
    copy_tree(&source.downloads_dir(), &output.downloads_dir())?;
    if manifest.files != index(&contents)? {
        return Err(MaintenanceError::InvalidBackup);
    }
    validate_profile(&output)?;
    stage.publish(&destination)?;
    Ok(profile_at(&destination))
}

fn copy_portable_metadata(source: &AppPaths, output: &AppPaths) -> Result<(), MaintenanceError> {
    let source_file = source.metadata_file();
    if entry(&source_file)?.is_none() {
        return Ok(());
    }
    // Never stage raw, potentially token-bearing links on the backup volume.
    let private = Stage::new(&source.data_dir().join("portable-metadata"))?;
    let sanitized = private.contents().join("metadata.sqlite3");
    snapshot(&source_file, &sanitized)?;
    {
        let db = rusqlite::Connection::open(&sanitized)?;
        db.execute_batch(
            "UPDATE posts SET preview_url = NULL, original_url = NULL
             WHERE preview_url IS NOT NULL OR original_url IS NOT NULL;
             VACUUM;",
        )?;
    }
    copy_file(&sanitized, &output.metadata_file())
}

fn validate_profile(paths: &AppPaths) -> Result<(), MaintenanceError> {
    AppConfig::load(paths)?;
    PreferenceStore::open(paths)?;
    RuleStore::open(paths)?;
    let path = paths.metadata_file();
    if let Some(db) = read_database(&path)? {
        validate_database(&db, &path)?;
        let version = db.pragma_query_value(None, "user_version", |row| row.get::<_, i32>(0))?;
        if !(1..=6).contains(&version)
            || db
                .prepare(
                    "SELECT 1 FROM posts WHERE preview_url IS NOT NULL OR original_url IS NOT NULL",
                )?
                .exists([])?
        {
            return Err(MaintenanceError::InvalidBackup);
        }
    }
    let path = paths.history_file();
    if let Some(db) = read_database(&path)? {
        validate_database(&db, &path)?;
        let version = db.pragma_query_value(None, "user_version", |row| row.get::<_, i32>(0))?;
        if version != 1 || db.prepare("SELECT 1 FROM recent")?.exists([])? {
            return Err(MaintenanceError::InvalidBackup);
        }
    }
    Ok(())
}

fn index(root: &Path) -> Result<Vec<BackupFile>, MaintenanceError> {
    let profile = profile_at(Path::new(""));
    let settings = settings_files(&profile);
    let mut files = Vec::new();
    for path in tree_files(root)? {
        if path == Path::new(MANIFEST) {
            continue;
        }
        if !settings.contains(&path)
            && path != profile.metadata_file()
            && path != profile.history_file()
            && !path.starts_with(profile.downloads_dir())
        {
            return Err(MaintenanceError::InvalidBackup);
        }
        let mut file = fs::File::open(root.join(&path))?;
        let mut digest = Sha256::new();
        let mut buffer = [0; 64 * 1024];
        let mut total = 0;
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            total += count as u64;
            digest.update(&buffer[..count]);
        }
        files.push(BackupFile {
            bytes: total,
            sha256: digest.finalize().into(),
            path,
        });
    }
    Ok(files)
}

fn read_manifest(root: &Path) -> Result<Manifest, MaintenanceError> {
    let path = root.join(MANIFEST);
    if !entry(&path)?.is_some_and(|meta| meta.is_file()) {
        return Err(MaintenanceError::InvalidBackup);
    }
    let manifest: Manifest = serde_json::from_reader(fs::File::open(path)?)?;
    if manifest.version != 1 || manifest.files != index(root)? {
        return Err(MaintenanceError::InvalidBackup);
    }
    Ok(manifest)
}
