//! `history.jsonl` and `history-bodies\`. An entry holds the unresolved request without typed
//! secrets; response bodies are encrypted.

use std::fs;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{Loaded, LocalError, LocalStore, MAX_LOCAL, Notice, Protector};
use crate::mask;
use crate::model::{ApiKeyPlacement, Request};
use crate::store::files::{self, FileError, disk};

const LIST: &str = "history.jsonl";
const BODIES: &str = "history-bodies";
/// Larger response bodies are not kept.
pub const MAX_KEPT_BODY: usize = 1024 * 1024;
/// The list is rewritten on every send, so it stays small; the oldest entries go first.
const MAX_LIST: usize = 32 * 1024 * 1024;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: u64,
    /// Unix time in milliseconds.
    pub when_ms: i64,
    pub method: String,
    /// Unresolved and masked.
    pub url: String,
    pub status: Option<u16>,
    pub duration_ms: u64,
    pub size: u64,
    pub has_body: bool,
    request: String,
}

impl std::fmt::Debug for HistoryEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HistoryEntry({})", self.id)
    }
}

impl HistoryEntry {
    /// To open the entry as a new unsaved request.
    pub fn request(&self) -> Result<Request, FileError> {
        files::request_from_text(&self.request)
    }
}

/// A finished send.
pub struct Sent<'a> {
    pub when_ms: i64,
    /// Unresolved; it is masked before it is stored.
    pub request: &'a Request,
    /// Name and place of the API key auth in effect, also when inherited.
    pub api_key: Option<(&'a str, ApiKeyPlacement)>,
    pub status: Option<u16>,
    pub duration_ms: u64,
    pub size: u64,
    /// Only if `Keep response bodies` is on.
    pub body: Option<&'a [u8]>,
}

impl<P: Protector> LocalStore<P> {
    fn body_path(&self, id: u64) -> PathBuf {
        self.folder.join(BODIES).join(format!("{id}.bin"))
    }

    /// Oldest first. A damaged line is left out and the file as it was is kept as `.bad`.
    pub fn load_history(&self) -> Loaded<Vec<HistoryEntry>> {
        let bytes = match self.read_raw(LIST) {
            Ok(found) => found.unwrap_or_default(),
            Err(_) => {
                self.block(LIST);
                return Loaded {
                    value: Vec::new(),
                    notice: Some(Notice::Unavailable(LIST)),
                };
            }
        };
        let mut entries = Vec::new();
        let mut damaged = false;
        for line in bytes.split(|&b| b == b'\n').filter(|line| !line.is_empty()) {
            match serde_json::from_slice::<HistoryEntry>(line) {
                Ok(entry) => entries.push(entry),
                Err(_) => damaged = true,
            }
        }
        let notice = damaged.then(|| {
            let notice = self.move_aside(LIST);
            // The lines that were read stay.
            let _ = self.write_history(&entries);
            notice
        });
        Loaded {
            value: entries,
            notice,
        }
    }

    fn write_history(&self, entries: &[HistoryEntry]) -> Result<(), LocalError> {
        let mut bytes = Vec::new();
        for entry in entries {
            serde_json::to_writer(&mut bytes, entry)
                .map_err(|_| LocalError::Io(io::ErrorKind::InvalidData))?;
            bytes.push(b'\n');
        }
        self.write(LIST, &bytes)
    }

    /// The highest id a kept body has; a damaged list may have lost its entry.
    fn highest_body(&self) -> Result<u64, LocalError> {
        let found = match fs::read_dir(self.folder.join(BODIES)) {
            Ok(found) => found,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(error) => return Err(error.into()),
        };
        let mut highest = 0;
        for entry in found {
            let path = entry?.path();
            let id = path
                .file_stem()
                .and_then(|stem| stem.to_str()?.parse().ok());
            highest = highest.max(id.unwrap_or(0));
        }
        Ok(highest)
    }

    fn write_body(&self, id: u64, body: &[u8]) -> Result<(), LocalError> {
        let protected = self.protector.protect(body)?;
        fs::create_dir_all(self.folder.join(BODIES))?;
        disk::write(&self.body_path(id), &protected, disk::Existing::Replace)?;
        Ok(())
    }

    /// Adds an entry and drops the oldest beyond `max_entries`.
    pub fn add_history(&self, sent: &Sent<'_>, max_entries: usize) -> Result<(), LocalError> {
        let mut entries = self.load_history().value;
        // A list that could not be read says nothing about the ids in use.
        if self.is_blocked(LIST) {
            return Err(LocalError::Blocked);
        }
        let listed = entries.iter().map(|e| e.id).max().unwrap_or(0);
        let id = listed.max(self.highest_body()?) + 1;
        let request = mask::for_history(sent.request, sent.api_key);
        let text = files::request_to_text(&request)
            .map_err(|_| LocalError::Io(io::ErrorKind::InvalidData))?;
        let body = sent.body.filter(|body| body.len() <= MAX_KEPT_BODY);
        if let Some(body) = body {
            self.write_body(id, body)?;
        }
        entries.push(HistoryEntry {
            id,
            when_ms: sent.when_ms,
            method: request.method,
            url: request.url,
            status: sent.status,
            duration_ms: sent.duration_ms,
            size: sent.size,
            has_body: body.is_some(),
            request: text,
        });
        let mut length: usize = entries.iter().map(|e| e.request.len() + e.url.len()).sum();
        let mut dropped = entries.len().saturating_sub(max_entries.max(1));
        length -= entries[..dropped]
            .iter()
            .map(|e| e.request.len() + e.url.len())
            .sum::<usize>();
        while length > MAX_LIST && dropped + 1 < entries.len() {
            length -= entries[dropped].request.len() + entries[dropped].url.len();
            dropped += 1;
        }
        self.write_history(&entries[dropped..])?;
        for old in entries[..dropped].iter().filter(|e| e.has_body) {
            // An orphan is harmless and goes with `Clear history`.
            let _ = fs::remove_file(self.body_path(old.id));
        }
        Ok(())
    }

    pub fn history_body(&self, id: u64) -> Option<Vec<u8>> {
        let protected = disk::read_up_to(&self.body_path(id), MAX_LOCAL).ok()?;
        self.protector.unprotect(&protected).ok()
    }

    /// `Clear history`: the list and the bodies.
    pub fn clear_history(&self) -> Result<(), LocalError> {
        self.write_history(&[])?;
        let folder = self.folder.join(BODIES);
        let found = match fs::read_dir(&folder) {
            Ok(found) => found,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        for entry in found {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "bin") {
                fs::remove_file(path)?;
            }
        }
        Ok(())
    }
}
