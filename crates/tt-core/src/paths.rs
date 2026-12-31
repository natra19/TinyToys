//! Where the app keeps its data.

use std::ffi::OsString;
use std::path::PathBuf;

const DATA_DIR_VARIABLE: &str = "TINYTOYS_DATA_DIR";
const APP_FOLDER: &str = "TinyToys";

/// The environment variables the paths depend on.
#[derive(Clone, Debug, Default)]
pub struct Environment {
    /// `TINYTOYS_DATA_DIR`
    pub data_dir: Option<OsString>,
    /// `APPDATA`
    pub app_data: Option<OsString>,
    /// `LOCALAPPDATA`
    pub local_app_data: Option<OsString>,
    /// The package's `LocalState` folder in an MSIX package. Not a variable: the app fills it.
    pub package_root: Option<PathBuf>,
}

impl Environment {
    /// Reads the real process environment.
    pub fn from_process() -> Self {
        Self {
            data_dir: std::env::var_os(DATA_DIR_VARIABLE),
            app_data: std::env::var_os("APPDATA"),
            local_app_data: std::env::var_os("LOCALAPPDATA"),
            package_root: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PathsError {
    #[error("the APPDATA environment variable is not set")]
    NoAppData,
    #[error("the LOCALAPPDATA environment variable is not set")]
    NoLocalAppData,
}

/// Every file and folder the app uses. Nothing is created here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppPaths {
    roaming: PathBuf,
    local: PathBuf,
}

impl AppPaths {
    /// `TINYTOYS_DATA_DIR`, when set, holds everything; an empty variable counts as unset.
    /// Else the package root, when there is one, holds everything.
    pub fn resolve(environment: &Environment) -> Result<Self, PathsError> {
        let set = |value: &Option<OsString>| {
            value
                .as_ref()
                .filter(|text| !text.is_empty())
                .map(PathBuf::from)
        };
        let one_root = set(&environment.data_dir).or_else(|| environment.package_root.clone());
        if let Some(root) = one_root {
            return Ok(Self {
                roaming: root.clone(),
                local: root,
            });
        }
        let roaming = set(&environment.app_data).ok_or(PathsError::NoAppData)?;
        let local = set(&environment.local_app_data).ok_or(PathsError::NoLocalAppData)?;
        Ok(Self {
            roaming: roaming.join(APP_FOLDER),
            local: local.join(APP_FOLDER),
        })
    }

    /// Resolves from the real process environment.
    pub fn from_env() -> Result<Self, PathsError> {
        Self::resolve(&Environment::from_process())
    }

    pub fn settings_file(&self) -> PathBuf {
        self.roaming.join("settings.toml")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.local.join("logs")
    }

    pub fn temp_dir(&self) -> PathBuf {
        self.local.join("temp")
    }

    pub fn notes_dir(&self) -> PathBuf {
        self.roaming.join("notes")
    }

    pub fn notes_trash_dir(&self) -> PathBuf {
        self.notes_dir().join("trash")
    }

    pub fn notes_layout_file(&self) -> PathBuf {
        self.local.join("notes-layout.toml")
    }

    /// The day files of the Performance history. Local: they never roam.
    pub fn history_dir(&self) -> PathBuf {
        self.local.join("history")
    }

    /// Local data of the HTTP Client (history, tabs, secrets). Local: it never roams.
    pub fn http_dir(&self) -> PathBuf {
        self.local.join("http")
    }

    /// Pictures written only to be dragged out; cleaned at the next start.
    pub fn capture_temp_dir(&self) -> PathBuf {
        self.local.join("capture-temp")
    }

    pub fn colors_file(&self) -> PathBuf {
        self.local.join("colors.toml")
    }
}

#[cfg(test)]
mod tests;
