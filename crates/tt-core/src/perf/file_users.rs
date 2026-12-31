//! Who is using a file, as Restart Manager reports it.

use std::fmt;

use super::ProcessIdentity;

#[derive(Clone, PartialEq, Eq)]
pub enum AppKind {
    /// An application with or without a main window.
    App,
    /// The service's short name.
    Service(String),
    Explorer,
    Console,
    /// Windows needs it.
    Critical,
    Unknown,
}

#[derive(Clone, PartialEq, Eq)]
pub struct FileUser {
    /// PID and start time: compare with the process snapshot before showing or ending it.
    pub identity: ProcessIdentity,
    /// The name Windows gives the application or service; may be empty. Never log it.
    pub name: String,
    pub kind: AppKind,
}

/// Leaves out the service name.
impl fmt::Debug for AppKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::App => "App",
            Self::Service(_) => "Service",
            Self::Explorer => "Explorer",
            Self::Console => "Console",
            Self::Critical => "Critical",
            Self::Unknown => "Unknown",
        })
    }
}

/// Leaves out the name.
impl fmt::Debug for FileUser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileUser")
            .field("identity", &self.identity)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}
