//! Reading and writing the settings file.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::{Settings, SettingsWarning, load};

#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("couldn't read the settings file")]
    Read(#[source] io::Error),
    #[error("couldn't back up the invalid settings file")]
    Backup(#[source] io::Error),
    #[error("couldn't write the settings file")]
    Write(#[source] io::Error),
    #[error("couldn't encode the settings")]
    Encode(#[source] toml::ser::Error),
    #[error("couldn't decode the settings")]
    Decode(#[source] toml::de::Error),
}

/// The result of loading.
#[derive(Clone, Debug, PartialEq)]
pub struct Loaded {
    pub settings: Settings,
    pub warnings: Vec<SettingsWarning>,
}

#[derive(Clone, Debug)]
pub struct SettingsStore {
    path: PathBuf,
}

impl SettingsStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A missing file gives defaults. `now` names the backup of an invalid file. On `Err` the
    /// file is still in place, so the caller must not save over it.
    pub fn load(&self, now: SystemTime) -> Result<Loaded, SettingsError> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(SettingsError::Read(error)),
        };
        let parsed = std::str::from_utf8(&bytes)
            .ok()
            .and_then(|text| text.parse::<toml::Table>().ok());
        let (settings, warnings) = match parsed {
            Some(document) => {
                let loaded = load::from_document(document).map_err(SettingsError::Decode)?;
                // the next save writes defaults over the rejected values, so keep the original
                if !loaded.1.is_empty() {
                    self.keep_copy(now).map_err(SettingsError::Backup)?;
                }
                loaded
            }
            None => {
                let backup = self.back_up(now).map_err(SettingsError::Backup)?;
                let warning = SettingsWarning::InvalidFile { backup };
                (Settings::default(), vec![warning])
            }
        };
        Ok(Loaded { settings, warnings })
    }

    /// Writes a temporary file next to the target, flushes it and renames it over the target.
    pub fn save(&self, settings: &Settings) -> Result<(), SettingsError> {
        let document = load::to_document(settings).map_err(SettingsError::Encode)?;
        let text = toml::to_string(&document).map_err(SettingsError::Encode)?;
        self.replace(text.as_bytes()).map_err(SettingsError::Write)
    }

    fn replace(&self, bytes: &[u8]) -> io::Result<()> {
        let folder = match self.path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        fs::create_dir_all(folder)?;
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        file.write_all(bytes)?;
        file.as_file().sync_all()?;
        crate::replace::replace(file, &self.path)
    }

    /// Renames the file to its backup name.
    fn back_up(&self, now: SystemTime) -> io::Result<PathBuf> {
        let backup = self.backup_name(now)?;
        fs::rename(&self.path, &backup)?;
        Ok(backup)
    }

    fn keep_copy(&self, now: SystemTime) -> io::Result<()> {
        fs::copy(&self.path, self.backup_name(now)?).map(drop)
    }

    /// `<name>.bad-<seconds since 1970>`, never that of an earlier backup.
    fn backup_name(&self, now: SystemTime) -> io::Result<PathBuf> {
        let seconds = now
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        let mut name = self.path.clone().into_os_string();
        name.push(format!(".bad-{seconds}"));
        let mut backup = PathBuf::from(&name);
        let mut copy = 1_u32;
        while backup.try_exists()? {
            let mut numbered = name.clone();
            numbered.push(format!("-{copy}"));
            backup = PathBuf::from(numbered);
            copy += 1;
        }
        Ok(backup)
    }
}
