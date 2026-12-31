//! A file a request sends: opened through the final-path check, and read only if the user
//! chose or allowed it on this PC, wherever it lies. The bytes come from the handle judged here.

use std::fs::File;
use std::path::{Path, PathBuf};

use tt_http::store::trust::{Reference, classify_reference};
use tt_win::final_path::{self, OpenError};

/// The most bytes of a body from disk.
const MAX_BODY_FILE: u64 = 2 * 1024 * 1024 * 1024;

pub(crate) struct Ready {
    pub(crate) file: File,
    pub(crate) length: u64,
    /// The final path, links resolved.
    pub(crate) path: PathBuf,
}

pub(crate) enum Gate {
    /// May be sent without a question.
    Send(Ready),
    /// Not chosen and not allowed: `Let this collection read a file?`
    Ask(Ready),
    /// A network or device location from a file: never opened.
    Network,
    /// Missing, unreadable or not a path; the message.
    Refused(String),
}

fn name_of(written: &str) -> String {
    let name = written.rsplit(['/', '\\']).next().unwrap_or(written);
    super::text::name(name)
}

fn unreadable(written: &str) -> Gate {
    Gate::Refused(format!("Couldn't read {}.", name_of(written)))
}

/// `root` is the canonical folder of the collection; `chosen` says whether the user picked or
/// allowed a final path on this PC.
pub(crate) fn gate(root: Option<&Path>, written: &str, chosen: &dyn Fn(&Path) -> bool) -> Gate {
    let reference = match root {
        Some(root) => classify_reference(root, written),
        // without a collection only a full path means anything, and nothing is inside
        None if written.starts_with(r"\\") || written.starts_with("//") => Reference::Network,
        None if Path::new(written).is_absolute() => Reference::Outside(PathBuf::from(written)),
        None => Reference::Invalid,
    };
    let (path, inside) = match &reference {
        Reference::Inside(path) => (path, true),
        Reference::Outside(path) => (path, false),
        Reference::Network => return Gate::Network,
        Reference::Invalid => return unreadable(written),
    };
    let opened = match final_path::open_local(path) {
        // the collection itself lies on a share the user opened
        Err(OpenError::Network) if inside && root.is_some() => {
            match root.map(|root| final_path::open_in_collection(root, path)) {
                Some(opened) => opened,
                None => return Gate::Network,
            }
        }
        other => other,
    };
    let opened = match opened {
        Ok(opened) => opened,
        Err(OpenError::Network | OpenError::Outside) => return Gate::Network,
        Err(_) => return unreadable(written),
    };
    let Ok(meta) = opened.file.metadata() else {
        return unreadable(written);
    };
    if meta.len() > MAX_BODY_FILE {
        return Gate::Refused("That file is larger than 2 GB.".to_owned());
    }
    // decided by where the file really is, not by what was written
    let trusted = chosen(&opened.path);
    let ready = Ready {
        file: opened.file,
        length: meta.len(),
        path: opened.path,
    };
    if trusted {
        Gate::Send(ready)
    } else {
        Gate::Ask(ready)
    }
}
