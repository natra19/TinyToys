//! Exclusive use of the desktop for one scenario, skips and the evidence folder.

use std::io::Write;
use std::path::PathBuf;

use tt_win::test_support::{DesktopSession, SessionError};

const EVIDENCE_VARIABLE: &str = "TINYTOYS_E2E_EVIDENCE";
const EVIDENCE: &str = concat!(env!("CARGO_MANIFEST_DIR"), r"\..\target\e2e-evidence");

/// Proof that this scenario owns keyboard, mouse, focus and global hotkeys.
///
/// The session fails the test if a modifier is down when it starts or ends. Declare it before
/// the app, so that it is checked after the app is gone.
pub struct Desk {
    pub id: &'static str,
    pub session: DesktopSession,
}

impl Desk {
    /// `None` after printing `SKIPPED`: the scenario must return, and it is not verified.
    pub fn acquire(id: &'static str) -> Option<Self> {
        // screenshots and coordinates must be in physical pixels
        let _ = winsafe::SetProcessDPIAware();
        match DesktopSession::acquire() {
            Ok(session) => Some(Self { id, session }),
            Err(error @ (SessionError::Locked | SessionError::UserActive | SessionError::Busy)) => {
                skip(id, &error.to_string());
                None
            }
            Err(error) => panic!("desktop session: {error}"),
        }
    }

    pub fn skip(&self, reason: &str) {
        skip(self.id, reason);
    }
}

fn skip(id: &str, reason: &str) {
    // written directly so that the test harness does not capture it
    let _ = writeln!(std::io::stderr(), "SKIPPED: {id}: {reason}");
}

/// `TINYTOYS_E2E_EVIDENCE`, or a dated folder under `target/e2e-evidence`.
pub fn evidence_dir() -> PathBuf {
    if let Some(folder) = std::env::var_os(EVIDENCE_VARIABLE) {
        return PathBuf::from(folder);
    }
    let now = winsafe::GetLocalTime();
    let date = format!("{:04}-{:02}-{:02}", now.wYear, now.wMonth, now.wDay);
    PathBuf::from(EVIDENCE).join(date)
}
