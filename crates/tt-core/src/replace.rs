//! Moving a finished temporary file over the one it replaces.

use std::io;
use std::path::Path;
use std::thread;
use std::time::Duration;

use tempfile::NamedTempFile;

const ACCESS_DENIED: i32 = 5;
const SHARING_VIOLATION: i32 = 32;
/// About 0.3 s in all.
const PAUSES_MS: [u64; 5] = [10, 20, 40, 80, 160];

/// Replaces `target`. Another program that has it open for a moment (a virus scanner, a sync
/// client, a backup) makes Windows refuse: that is tried again for a short time.
pub fn replace(mut file: NamedTempFile, target: &Path) -> io::Result<()> {
    for pause in PAUSES_MS {
        let refused = match file.persist(target) {
            Ok(_) => return Ok(()),
            Err(refused) => refused,
        };
        let busy = matches!(
            refused.error.raw_os_error(),
            Some(ACCESS_DENIED | SHARING_VIOLATION)
        );
        // a read-only file or a folder stays refused
        let replaceable =
            std::fs::metadata(target).is_ok_and(|m| m.is_file() && !m.permissions().readonly());
        if !busy || !replaceable {
            return Err(refused.error);
        }
        file = refused.file;
        thread::sleep(Duration::from_millis(pause));
    }
    file.persist(target).map(drop).map_err(|error| error.error)
}

#[cfg(all(test, windows))]
mod tests;
