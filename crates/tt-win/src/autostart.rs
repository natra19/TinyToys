//! Starting with Windows, through the per-user Run key.

use crate::registry;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

#[derive(Debug, thiserror::Error)]
#[error("startup entry: {0}")]
pub struct AutostartError(#[from] windows::core::Error);

/// One value in a Run key.
#[derive(Debug, Clone)]
pub struct Autostart {
    subkey: String,
    name: String,
}

impl Autostart {
    /// The value `name` in the user's real Run key.
    pub fn new(name: &str) -> Self {
        Self::in_key(RUN_KEY, name)
    }

    /// The same under another subkey of `HKEY_CURRENT_USER`, for tests.
    pub fn in_key(subkey: &str, name: &str) -> Self {
        Self {
            subkey: subkey.into(),
            name: name.into(),
        }
    }

    /// The registered command line, if any.
    pub fn get(&self) -> Result<Option<String>, AutostartError> {
        Ok(registry::read_string(&self.subkey, &self.name)?)
    }

    /// `command` is a full command line: quote a path that contains spaces.
    pub fn set(&self, command: &str) -> Result<(), AutostartError> {
        Ok(registry::write_string(&self.subkey, &self.name, command)?)
    }

    pub fn remove(&self) -> Result<(), AutostartError> {
        Ok(registry::delete_value(&self.subkey, &self.name)?)
    }
}

#[cfg(test)]
mod tests;
