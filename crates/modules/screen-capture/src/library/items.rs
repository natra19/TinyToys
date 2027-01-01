//! Which files the window shows, how they are read and how they are headed. Pure except for
//! [`scan`].

use std::fmt;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use tt_core::convert::LocalTime;

use crate::record::text;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Picture,
    Video,
    Gif,
}

impl Kind {
    pub(crate) fn of(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        match extension.as_str() {
            "png" => Some(Self::Picture),
            "mp4" => Some(Self::Video),
            "gif" => Some(Self::Gif),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tab {
    #[default]
    All,
    Pictures,
    Recordings,
}

impl Tab {
    fn holds(self, kind: Kind) -> bool {
        match self {
            Self::All => true,
            Self::Pictures => kind == Kind::Picture,
            Self::Recordings => kind != Kind::Picture,
        }
    }
}

/// One file.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Item {
    pub path: PathBuf,
    pub name: String,
    pub kind: Kind,
    pub bytes: u64,
    pub modified: SystemTime,
    /// `modified` in local time.
    pub when: LocalTime,
    /// Kept in the cloud only: reading it would download it.
    pub away: bool,
}

/// No name and no path.
impl fmt::Debug for Item {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Item")
            .field("kind", &self.kind)
            .field("bytes", &self.bytes)
            .finish_non_exhaustive()
    }
}

/// The effective folders of captures and recordings.
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Folders {
    pub screenshots: Option<PathBuf>,
    pub recordings: Option<PathBuf>,
}

impl Folders {
    /// Each folder once, also when both settings name the same one.
    pub(crate) fn list(&self) -> Vec<PathBuf> {
        let mut list: Vec<PathBuf> = Vec::new();
        for folder in [&self.screenshots, &self.recordings].into_iter().flatten() {
            if !list.iter().any(|known| same_folder(known, folder)) {
                list.push(folder.clone());
            }
        }
        list
    }

    /// The folder `Open folder` means on a tab.
    pub(crate) fn of_tab(&self, tab: Tab) -> Option<&PathBuf> {
        match tab {
            Tab::All | Tab::Pictures => self.screenshots.as_ref(),
            Tab::Recordings => self.recordings.as_ref(),
        }
    }
}

fn same_folder(a: &Path, b: &Path) -> bool {
    let plain = |path: &Path| {
        let full = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let text = full.to_string_lossy().to_lowercase();
        text.trim_end_matches(['\\', '/']).to_owned()
    };
    plain(a) == plain(b)
}

/// What the folders hold.
#[derive(Clone, Debug, Default)]
pub(crate) struct Listing {
    /// Newest first.
    pub items: Vec<Item>,
    /// How many folders could not be read, and how many were asked.
    pub unreadable: usize,
    pub folders: usize,
}

const HIDDEN: u32 = 0x2;
const SYSTEM: u32 = 0x4;
const TEMPORARY: u32 = 0x100;
/// `OFFLINE`, `RECALL_ON_OPEN`, `RECALL_ON_DATA_ACCESS`.
const AWAY: u32 = 0x1000 | 0x4_0000 | 0x40_0000;
/// The names TinyToys gives its own unfinished files.
const OWN: &str = ".tinytoys-";

/// The pictures and recordings directly in `folders`. A folder that is not there yet is empty.
/// Blocks: call it on a worker thread.
pub(crate) fn scan(folders: &[PathBuf], local: impl Fn(SystemTime) -> LocalTime) -> Listing {
    let mut listing = Listing {
        folders: folders.len(),
        ..Listing::default()
    };
    for folder in folders {
        let entries = match std::fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => {
                tracing::debug!(kind = ?error.kind(), "a capture folder was not read");
                listing.unreadable += 1;
                continue;
            }
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(kind) = Kind::of(&path) else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            // does not follow links
            let Ok(data) = entry.metadata() else {
                continue;
            };
            let attributes = data.file_attributes();
            if !data.is_file()
                || attributes & (HIDDEN | SYSTEM | TEMPORARY) != 0
                || name.starts_with(OWN)
            {
                continue;
            }
            let modified = data.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            listing.items.push(Item {
                path,
                name,
                kind,
                bytes: data.len(),
                modified,
                when: local(modified),
                away: attributes & AWAY != 0,
            });
        }
    }
    listing.items.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.name.cmp(&b.name))
    });
    listing
}

/// The items of a tab whose name holds `query`, as positions in `items`.
pub(crate) fn matching(items: &[Item], tab: Tab, query: &str) -> Vec<usize> {
    let needle = query.trim().to_lowercase();
    items
        .iter()
        .enumerate()
        .filter(|(_, item)| tab.holds(item.kind))
        .filter(|(_, item)| needle.is_empty() || item.name.to_lowercase().contains(&needle))
        .map(|(at, _)| at)
        .collect()
}

/// Days since 1970-01-01 of a date of the Gregorian calendar.
fn day_number(time: LocalTime) -> i64 {
    let (month, day) = (i64::from(time.month), i64::from(time.day));
    let year = i64::from(time.year) - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    era * 146_097 + day_of_era - 719_468
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// `Today`, `Yesterday`, else `28 December 2026`.
pub(crate) fn heading(when: LocalTime, today: LocalTime) -> String {
    match day_number(today) - day_number(when) {
        0 => "Today".to_owned(),
        1 => "Yesterday".to_owned(),
        _ => {
            let month = MONTHS
                .get(usize::from(when.month).wrapping_sub(1))
                .copied()
                .unwrap_or_default();
            format!("{} {month} {}", when.day, when.year)
        }
    }
}

/// The headings of the shown items, each with how many follow it.
pub(crate) fn groups(items: &[Item], shown: &[usize], today: LocalTime) -> Vec<(String, usize)> {
    let mut groups: Vec<(String, usize)> = Vec::new();
    for &at in shown {
        let name = heading(items[at].when, today);
        match groups.last_mut() {
            Some((last, count)) if *last == name => *count += 1,
            _ => groups.push((name, 1)),
        }
    }
    groups
}

/// `14:20 · 1.2 MB`.
pub(crate) fn meta(item: &Item) -> String {
    format!(
        "{:02}:{:02} \u{b7} {}",
        item.when.hour,
        item.when.minute,
        text::size(item.bytes)
    )
}
