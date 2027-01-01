//! The pure parts, the worker's queue and the window on a fake disk. Real files only in
//! temporary folders.

mod shots;
mod window;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use tt_core::capture::Picture;
use tt_core::convert::LocalTime;
use tt_win::recycle::Recycle;
use tt_win::shell_items::IconImage;

use super::cache::Cache;
use super::disk::Disk;
use super::items::{self, Folders, Item, Kind, Listing, Tab};
use super::layout::{Layout, Move};
use super::names::{self, NameError};
use super::selection::Selection;
use super::worker::{Job, Key, Purpose, Queue, Wanted, Work};

pub(crate) fn at(month: u8, day: u8, hour: u8, minute: u8) -> LocalTime {
    LocalTime {
        year: 2026,
        month,
        day,
        hour,
        minute,
        second: 0,
    }
}

pub(crate) fn item(name: &str, when: LocalTime) -> Item {
    let path = Path::new(r"C:\fake").join(name);
    Item {
        kind: Kind::of(&path).expect("a kind the window shows"),
        name: name.to_owned(),
        path,
        bytes: 1_200_000,
        modified: SystemTime::UNIX_EPOCH,
        when,
        away: false,
    }
}

/// A synthetic picture: bands of colour that differ by `seed`.
pub(crate) fn image(width: u32, height: u32, seed: u32) -> IconImage {
    let colors = [[207, 224, 214], [241, 223, 194], [214, 220, 240]];
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let bar = y < height / 6;
            let band = if x < width / 3 { 0 } else { 1 };
            let [r, g, b] = if bar {
                [52, 60, 76]
            } else {
                colors[((seed + band) % 3) as usize]
            };
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
    }
    IconImage {
        width,
        height,
        rgba,
    }
}

/// Answers from memory and notes what was asked.
#[derive(Default)]
pub(crate) struct FakeDisk {
    pub items: Mutex<Vec<Item>>,
    pub calls: Mutex<Vec<String>>,
    /// Too large for the Recycle Bin.
    pub cannot: Mutex<Vec<String>>,
    /// Refuses to be deleted.
    pub refuses: Mutex<Vec<String>>,
    pub unreadable: Mutex<usize>,
}

fn name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn names_of(paths: &[PathBuf]) -> String {
    paths.iter().map(|p| name(p)).collect::<Vec<_>>().join(", ")
}

impl FakeDisk {
    pub(crate) fn with(items: Vec<Item>) -> Self {
        Self {
            items: Mutex::new(items),
            ..Self::default()
        }
    }

    fn note(&self, call: String) {
        self.calls.lock().expect("calls").push(call);
    }

    pub(crate) fn taken(&self) -> Vec<String> {
        std::mem::take(&mut *self.calls.lock().expect("calls"))
    }

    fn drop_item(&self, path: &Path) {
        self.items.lock().expect("items").retain(|i| i.path != path);
    }

    fn holds(list: &Mutex<Vec<String>>, path: &Path) -> bool {
        list.lock().expect("list").contains(&name(path))
    }
}

impl Disk for FakeDisk {
    fn scan(&self, _: &[PathBuf]) -> Listing {
        Listing {
            items: self.items.lock().expect("items").clone(),
            unreadable: *self.unreadable.lock().expect("count"),
            folders: 2,
        }
    }

    fn today(&self) -> LocalTime {
        at(12, 31, 18, 0)
    }

    fn thumbnail(&self, path: &Path, side: u32) -> Option<IconImage> {
        let name = name(path);
        if name.starts_with("broken") {
            return None;
        }
        let seed = name.bytes().map(u32::from).sum();
        let tall = name.contains("tall");
        let (width, height) = if tall {
            (side / 3, side * 10 / 16)
        } else {
            (side, side * 9 / 16)
        };
        Some(image(width.max(1), height.max(1), seed))
    }

    fn length(&self, _: &Path) -> Option<Duration> {
        Some(Duration::from_secs(42))
    }

    fn load(&self, path: &Path) -> Option<Picture> {
        self.note(format!("load {}", name(path)));
        let picture = image(640, 400, 1);
        Picture::new(picture.width, picture.height, picture.rgba)
    }

    fn copy_picture(&self, _: &Picture, file: &Path) -> bool {
        self.note(format!("copy picture {}", name(file)));
        true
    }

    fn copy_files(&self, files: &[PathBuf]) -> bool {
        self.note(format!("copy files {}", names_of(files)));
        true
    }

    fn copy_text(&self, text: String) -> bool {
        self.note(format!("copy text {text}"));
        true
    }

    fn recycle(&self, path: &Path) -> io::Result<Recycle> {
        self.note(format!("recycle {}", name(path)));
        if Self::holds(&self.refuses, path) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if Self::holds(&self.cannot, path) {
            return Ok(Recycle::NotPossible);
        }
        self.drop_item(path);
        Ok(Recycle::Recycled)
    }

    fn delete_for_good(&self, path: &Path) -> io::Result<()> {
        self.note(format!("delete for good {}", name(path)));
        self.drop_item(path);
        Ok(())
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.note(format!("rename {} to {}", name(from), name(to)));
        let mut items = self.items.lock().expect("items");
        let taken = name(to).to_lowercase();
        if items.iter().any(|i| i.name.to_lowercase() == taken) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        if let Some(item) = items.iter_mut().find(|i| i.path == from) {
            item.path = to.to_path_buf();
            item.name = name(to);
        }
        Ok(())
    }

    fn open(&self, path: &Path) -> bool {
        self.note(format!("open {}", name(path)));
        true
    }

    fn reveal(&self, path: &Path) -> bool {
        self.note(format!("reveal {}", name(path)));
        true
    }

    fn drag(&self, files: Vec<PathBuf>, _: isize, _: Box<dyn FnOnce() + Send>) {
        self.note(format!("drag {}", names_of(&files)));
    }
}

fn utc(time: SystemTime, offset_hours: u64) -> LocalTime {
    let seconds = time
        .duration_since(SystemTime::UNIX_EPOCH)
        .expect("after 1970")
        .as_secs()
        + offset_hours * 3600;
    at(
        1,
        1 + (seconds / 86_400) as u8,
        (seconds / 3600 % 24) as u8,
        (seconds / 60 % 60) as u8,
    )
}

#[test]
fn only_pictures_and_recordings_of_the_folders_themselves_are_listed() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path();
    for file in [
        "a.png",
        "b.MP4",
        "c.gif",
        "d.jpg",
        "e.png.part",
        ".tinytoys-1.png",
        "notes.txt",
    ] {
        fs::write(path.join(file), b"x").expect("written");
    }
    fs::create_dir(path.join("inner")).expect("made");
    fs::write(path.join("inner").join("f.png"), b"x").expect("written");
    fs::create_dir(path.join("folder.png")).expect("made");
    let folders = Folders {
        screenshots: Some(path.to_path_buf()),
        // the same one, spelled otherwise
        recordings: Some(PathBuf::from(
            path.display().to_string().to_uppercase() + "\\",
        )),
    };
    assert_eq!(folders.list().len(), 1);
    let listing = items::scan(&folders.list(), |time| utc(time, 0));
    let mut found: Vec<_> = listing.items.iter().map(|i| i.name.as_str()).collect();
    found.sort_unstable();
    assert_eq!(found, ["a.png", "b.MP4", "c.gif"]);
    assert_eq!((listing.unreadable, listing.folders), (0, 1));
}

#[test]
fn a_folder_that_is_not_there_is_empty_and_a_file_as_folder_cannot_be_read() {
    let folder = tempfile::tempdir().expect("a folder");
    let file = folder.path().join("file");
    fs::write(&file, b"x").expect("written");
    let listing = items::scan(&[folder.path().join("none"), file], |time| utc(time, 0));
    assert!(listing.items.is_empty());
    assert_eq!((listing.unreadable, listing.folders), (1, 2));
}

#[test]
fn headings_follow_the_local_day() {
    let today = at(12, 31, 0, 5);
    assert_eq!(items::heading(at(12, 31, 0, 0), today), "Today");
    assert_eq!(items::heading(at(12, 30, 23, 59), today), "Yesterday");
    assert_eq!(
        items::heading(at(12, 29, 23, 59), today),
        "29 December 2026"
    );
    let new_year = LocalTime {
        year: 2027,
        ..at(1, 1, 9, 0)
    };
    assert_eq!(items::heading(at(12, 31, 9, 0), new_year), "Yesterday");
    // one moment, two days, by where the user is
    let moment = SystemTime::UNIX_EPOCH + Duration::from_secs(23 * 3600);
    assert_eq!(utc(moment, 0).day, 1);
    assert_eq!(utc(moment, 2).day, 2);
}

#[test]
fn tabs_search_and_groups() {
    let items = [
        item("Shot one.png", at(12, 31, 14, 20)),
        item("clip.mp4", at(12, 31, 9, 0)),
        item("move.gif", at(12, 30, 9, 0)),
        item("shot two.png", at(12, 1, 9, 0)),
    ];
    assert_eq!(items::matching(&items, Tab::All, "").len(), 4);
    assert_eq!(items::matching(&items, Tab::Pictures, ""), [0, 3]);
    assert_eq!(items::matching(&items, Tab::Recordings, ""), [1, 2]);
    assert_eq!(items::matching(&items, Tab::All, " SHOT "), [0, 3]);
    let shown = items::matching(&items, Tab::All, "");
    let groups = items::groups(&items, &shown, at(12, 31, 18, 0));
    assert_eq!(
        groups,
        [
            ("Today".to_owned(), 2),
            ("Yesterday".to_owned(), 1),
            ("1 December 2026".to_owned(), 1)
        ]
    );
    assert_eq!(items::meta(&items[0]), "14:20 \u{b7} 1.1 MB");
    let said = format!("{:?}", items[0]);
    assert!(!said.contains("Shot") && !said.contains("fake"), "{said}");
}

#[test]
fn new_names_keep_the_extension_and_say_what_is_wrong() {
    let new = |typed| names::new_name(typed, "old.png");
    assert_eq!(new(" new "), Ok(Some("new.png".to_owned())));
    assert_eq!(new("new.PNG"), Ok(Some("new.png".to_owned())));
    assert_eq!(new("old"), Ok(None));
    assert_eq!(new("Old"), Ok(Some("Old.png".to_owned())));
    assert_eq!(new("  "), Err(NameError::Empty));
    assert_eq!(new("a\\b"), Err(NameError::Characters));
    assert_eq!(new("what?"), Err(NameError::Characters));
    assert_eq!(new("dot."), Err(NameError::Ending));
    assert_eq!(new("com1"), Err(NameError::Reserved));
    assert_eq!(new("NUL.x"), Err(NameError::Reserved));
    assert_eq!(new(&"a".repeat(260)), Err(NameError::TooLong));
    assert_eq!(names::edited_name("a.b.png"), "a.b (edited).png");
    assert_eq!(names::edited_name("a (edited).png"), "a (edited).png");
}

#[test]
fn a_selection_toggles_and_ranges() {
    let paths: Vec<PathBuf> = (0..6).map(|i| PathBuf::from(i.to_string())).collect();
    let order: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
    let mut selection = Selection::default();
    selection.toggle(order[1]);
    selection.range(&order, order[3], None);
    assert_eq!(selection.len(), 3);
    // the anchor stays
    selection.range(&order, order[0], None);
    assert_eq!(selection.len(), 2);
    selection.all(&order);
    selection.retain(|path| path != order[2]);
    assert_eq!(selection.len(), 5);
    selection.rename(order[0], Path::new("new"));
    assert!(selection.contains(Path::new("new")) && !selection.contains(order[0]));
    selection.clear();
    assert!(selection.is_empty());
}

#[test]
fn the_grid_moves_by_tiles_and_rows() {
    // four columns; five items today, two before
    let layout = Layout::new(880.0, &[5, 2]);
    let step = |from, to| layout.step(from, to, 400.0);
    assert_eq!(step(0, Move::Right), 1);
    assert_eq!(step(0, Move::Left), 0);
    assert_eq!(step(1, Move::Down), 4);
    assert_eq!(step(4, Move::Down), 5);
    assert_eq!(step(6, Move::Up), 4);
    assert_eq!(step(2, Move::End), 6);
    assert_eq!(step(6, Move::Home), 0);
    assert_eq!(step(0, Move::PageDown), 5);
    assert!(layout.reveal(6, 0.0, 400.0) > 0.0);
    assert_eq!(layout.reveal(0, 100.0, 400.0), 0.0);
}

#[test]
fn the_cache_keeps_no_more_than_its_bound() {
    let mut cache = Cache::new(3);
    for key in 0..3 {
        cache.insert(key, key);
    }
    // used, so it outlives the next
    cache.get(&0);
    cache.insert(3, 3);
    assert_eq!(cache.len(), 3);
    assert!(cache.get(&0).is_some() && cache.get(&1).is_none());
}

fn wanted(name: &str) -> Wanted {
    Wanted {
        key: Key {
            path: PathBuf::from(name),
            modified: SystemTime::UNIX_EPOCH,
            bytes: 1,
        },
        side: 256,
        video: false,
    }
}

#[test]
fn what_the_user_asks_comes_first_and_old_thumbnail_requests_are_dropped() {
    let mut queue = Queue::default();
    queue.want(vec![wanted("old")]);
    queue.want(vec![wanted("first"), wanted("second")]);
    queue.push(Job::Load {
        path: PathBuf::from("a"),
        purpose: Purpose::Edit,
    });
    assert!(matches!(queue.next(), Some(Work::Job(_))));
    for name in ["first", "second"] {
        let Some(Work::Thumbnail(next)) = queue.next() else {
            panic!("a thumbnail");
        };
        assert_eq!(next.key.path, Path::new(name));
    }
    assert!(queue.next().is_none());
}
