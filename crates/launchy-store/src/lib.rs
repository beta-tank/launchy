#![forbid(unsafe_code)]

use launchy_core::{Direction, Event, Invalid, Ports, Profile, Report};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    env,
    fs::{self, File, TryLockError},
    io::{self, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use uuid::Uuid;

const SCHEMA_VERSION: u64 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub schema_version: u64,
    pub revision: u64,
    pub settings: Settings,
    pub profiles: Vec<Profile>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            revision: 0,
            settings: Settings::default(),
            profiles: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub theme: Theme,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Another run is in progress.")]
    Busy,
    #[error("The configuration changed. Reload it and try again.")]
    Conflict,
    #[error("Unknown profile or step for this direction.")]
    InvalidInput,
    #[error("Running profile actions requires Windows.")]
    UnsupportedPlatform,
    #[error("LOCALAPPDATA is not set. Cannot locate the Launchy configuration.")]
    LocalAppData,
    #[error("Cannot access {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("Invalid JSON configuration at {path}: {source}")]
    Json {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("Unsupported configuration version {version} at {path}. Expected {SCHEMA_VERSION}.")]
    SchemaVersion { path: PathBuf, version: u64 },
    #[error("Invalid configuration at {path}: {source}")]
    InvalidConfig {
        path: PathBuf,
        #[source]
        source: Invalid,
    },
    #[error("Cannot increment the configuration revision at {path}.")]
    RevisionOverflow { path: PathBuf },
    #[error("The configuration at {path} would change during serialization.")]
    RoundTrip { path: PathBuf },
}

#[derive(Clone)]
pub struct Store {
    root: PathBuf,
}

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn local() -> Result<Store, Error> {
        let app_data = env::var_os("LOCALAPPDATA")
            .filter(|path| !path.is_empty())
            .ok_or(Error::LocalAppData)?;
        Ok(Self::new(PathBuf::from(app_data).join("Launchy")))
    }

    pub fn path(&self) -> PathBuf {
        self.root.join("config.json")
    }

    pub fn load(&self) -> Result<Config, Error> {
        let _lock = self.lock_config()?;
        read_config(&self.path())
    }

    pub fn save(&self, config: &Config) -> Result<Config, Error> {
        self.save_before_replace(config, || Ok(()))
    }

    fn save_before_replace(
        &self,
        config: &Config,
        before_replace: impl FnOnce() -> io::Result<()>,
    ) -> Result<Config, Error> {
        let _lock = self.lock_config()?;
        let path = self.path();
        let current = read_config(&path)?;
        if current.revision != config.revision {
            return Err(Error::Conflict);
        }

        let mut saved = config.clone();
        saved.revision = current
            .revision
            .checked_add(1)
            .ok_or_else(|| Error::RevisionOverflow { path: path.clone() })?;
        let mut bytes = serde_json::to_vec_pretty(&saved).map_err(|source| Error::Json {
            path: path.clone(),
            source,
        })?;
        bytes.push(b'\n');
        if decode_config(&bytes, &path)? != saved {
            return Err(Error::RoundTrip { path });
        }

        // tempfile passes paths verbatim to Windows. Canonicalize the existing
        // parent so the temporary file also supports long paths.
        #[cfg(windows)]
        let directory = fs::canonicalize(&self.root).map_err(|source| io_error(&path, source))?;
        #[cfg(not(windows))]
        let directory = &self.root;
        let mut temporary =
            NamedTempFile::new_in(directory.as_path()).map_err(|source| io_error(&path, source))?;
        temporary
            .write_all(&bytes)
            .and_then(|()| temporary.flush())
            .and_then(|()| temporary.as_file().sync_all())
            .and_then(|()| before_replace())
            .map_err(|source| io_error(&path, source))?;
        // keep() clears FILE_ATTRIBUTE_TEMPORARY. Unlike tempfile 3.27's
        // MoveFileExW alone, std::fs::rename also supports Windows readers
        // that opened the old version with FILE_SHARE_DELETE (rust-lang/rust#123985).
        let (_, source_path) = temporary
            .keep()
            .map_err(|failure| io_error(&path, failure.error))?;
        if let Err(source) = fs::rename(&source_path, directory.join("config.json")) {
            let _ = fs::remove_file(source_path);
            return Err(io_error(&path, source));
        }
        Ok(saved)
    }

    pub fn run(
        &self,
        profile: Uuid,
        direction: Direction,
        skip: &HashSet<Uuid>,
        expected: Option<u64>,
        ports: Option<&mut Ports<'_>>,
        events: &mut dyn FnMut(Event),
    ) -> Result<Report, Error> {
        let path = self.root.join("run.lock");
        let run_lock = self.open_lock(&path)?;
        match run_lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(Error::Busy),
            Err(TryLockError::Error(source)) => return Err(io_error(&path, source)),
        }

        // load() releases config.lock before core or an event handler can call out.
        let config = self.load()?;
        if expected.is_some_and(|revision| revision != config.revision) {
            return Err(Error::Conflict);
        }
        let snapshot = config
            .profiles
            .iter()
            .find(|candidate| candidate.id == profile)
            .ok_or(Error::InvalidInput)?;
        let steps = snapshot.steps(direction);
        if skip
            .iter()
            .any(|id| !steps.iter().any(|step| step.id == *id))
        {
            return Err(Error::InvalidInput);
        }
        let ports = ports.ok_or(Error::UnsupportedPlatform)?;
        launchy_core::run(snapshot, direction, skip, ports, events).map_err(|_| Error::InvalidInput)
    }

    fn lock_config(&self) -> Result<File, Error> {
        let path = self.root.join("config.lock");
        let lock = self.open_lock(&path)?;
        lock.lock().map_err(|source| io_error(&path, source))?;
        Ok(lock)
    }

    fn open_lock(&self, path: &Path) -> Result<File, Error> {
        fs::create_dir_all(&self.root).map_err(|source| io_error(&self.root, source))?;
        File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(|source| io_error(path, source))
    }
}

fn io_error(path: &Path, source: io::Error) -> Error {
    Error::Io {
        path: path.to_owned(),
        source,
    }
}

fn read_config(path: &Path) -> Result<Config, Error> {
    match fs::read(path) {
        Ok(bytes) => decode_config(&bytes, path),
        Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(Config::default()),
        Err(source) => Err(io_error(path, source)),
    }
}

fn decode_config(bytes: &[u8], path: &Path) -> Result<Config, Error> {
    let json_error = |source| Error::Json {
        path: path.to_owned(),
        source,
    };
    let document: serde_json::Value = serde_json::from_slice(bytes).map_err(json_error)?;
    if let Some(version) = document["schema_version"].as_u64()
        && version != SCHEMA_VERSION
    {
        return Err(Error::SchemaVersion {
            path: path.to_owned(),
            version,
        });
    }

    // serde accepts positional arrays for named structs. Only object forms
    // belong to schema 1. Decode again from bytes to detect duplicate keys.
    if !document["settings"].is_object()
        || !document["profiles"].as_array().is_some_and(|profiles| {
            profiles.iter().all(|profile| {
                ["launch", "shutdown"].iter().all(|&key| {
                    profile[key]
                        .as_array()
                        .is_some_and(|steps| steps.iter().all(serde_json::Value::is_object))
                })
            })
        })
    {
        return Err(Error::InvalidConfig {
            path: path.to_owned(),
            source: Invalid("Settings, profiles and steps must be JSON objects."),
        });
    }
    drop(document);
    let config: Config = serde_json::from_slice(bytes).map_err(json_error)?;
    validate_profiles(&config.profiles).map_err(|source| Error::InvalidConfig {
        path: path.to_owned(),
        source,
    })?;
    Ok(config)
}

fn validate_profiles(profiles: &[Profile]) -> Result<(), Invalid> {
    let mut ids = HashSet::new();
    for profile in profiles {
        // Profile deserialization already checked its actions and links.
        let step_ids = profile
            .launch
            .iter()
            .chain(&profile.shutdown)
            .map(|step| step.id);
        if !ids.insert(profile.id) || !step_ids.into_iter().all(|id| ids.insert(id)) {
            return Err(Invalid(
                "Profile and step IDs must be unique in the configuration.",
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_before_replacement_leaves_original_and_removes_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let mut draft = store.save(&Config::default()).unwrap();
        let original = std::fs::read(store.path()).unwrap();
        draft.settings.theme = Theme::Light;
        let error = store
            .save_before_replace(&draft, || {
                assert_eq!(std::fs::read(store.path()).unwrap(), original);
                Err(std::io::Error::other("injected failure"))
            })
            .unwrap_err();
        assert!(error.to_string().contains("injected failure"));
        assert_eq!(std::fs::read(store.path()).unwrap(), original);
        assert_eq!(store.load().unwrap().settings.theme, Theme::Dark);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
        assert_eq!(store.save(&draft).unwrap().settings.theme, Theme::Light);
    }

    #[test]
    fn failed_rename_removes_only_the_staged_file() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let error = store
            .save_before_replace(&Config::default(), || fs::create_dir(store.path()))
            .unwrap_err();
        assert!(matches!(error, Error::Io { .. }));
        assert!(store.path().is_dir());
        assert!(dir.path().join("config.lock").is_file());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
