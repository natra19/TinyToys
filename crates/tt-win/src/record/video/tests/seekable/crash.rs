//! The work cut off or failing after every write: the recording still opens or is recovered.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

use super::{Encoded, TAKE, Take, content, reader, record, streams};
use crate::record::video::mf::Runtime;
use crate::record::video::seekable::{Disk, switch};
use crate::record::video::{Recovery, recover};

/// A disk that takes `left` more bytes. When they are used up, the write that did not fit is
/// done in part and fails; with `dead` nothing works afterwards, as after a crash.
struct Failing {
    file: File,
    left: usize,
    dead: bool,
    crash: bool,
}

impl Failing {
    fn open(path: &Path, left: usize, crash: bool) -> Self {
        let file = OpenOptions::new().read(true).write(true).open(path);
        Self {
            file: file.unwrap(),
            left,
            dead: false,
            crash,
        }
    }

    fn alive(&self) -> io::Result<()> {
        match self.dead {
            true => Err(io::ErrorKind::Other.into()),
            false => Ok(()),
        }
    }
}

impl Disk for Failing {
    fn length(&mut self) -> io::Result<u64> {
        self.file.length()
    }

    fn read_at(&mut self, at: u64, into: &mut [u8]) -> io::Result<()> {
        self.file.read_at(at, into)
    }

    fn write_at(&mut self, at: u64, data: &[u8]) -> io::Result<()> {
        self.alive()?;
        if data.len() <= self.left {
            self.left -= data.len();
            return self.file.write_at(at, data);
        }
        // A write of 16 bytes inside a sector happens or does not.
        if data.len() > 16 {
            self.file.write_at(at, &data[..self.left])?;
        }
        // Else the next writes work: putting back what was there takes no new room.
        self.dead = self.crash;
        self.left = usize::MAX;
        Err(io::ErrorKind::StorageFull.into())
    }

    fn sync(&mut self) -> io::Result<()> {
        self.alive()
    }

    fn set_length(&mut self, length: u64) -> io::Result<()> {
        self.alive()?;
        self.file.set_length(length)
    }
}

fn same(a: &[Vec<Encoded>], b: &[Vec<Encoded>]) -> bool {
    let sample = |(a, b): (&Encoded, &Encoded)| content(&a.bytes) == content(&b.bytes);
    let stream =
        |(a, b): (&Vec<Encoded>, &Vec<Encoded>)| a.len() == b.len() && a.iter().zip(b).all(sample);
    a.len() == b.len() && a.iter().zip(b).all(stream)
}

#[test]
fn a_crash_or_a_full_disk_at_any_point_loses_nothing() {
    let _limit = super::super::time_limit(90);
    let _runtime = Runtime::start().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let take = Take {
        pictures: 45,
        ..TAKE
    };
    let original = record(folder.path(), "o.mp4", take);
    let whole = std::fs::read(&original).unwrap();
    let wanted = streams(&original);
    let index = {
        let copy = folder.path().join("n.mp4");
        std::fs::write(&copy, &whole).unwrap();
        assert!(switch(&mut Failing::open(&copy, usize::MAX, false)).unwrap());
        std::fs::metadata(&copy).unwrap().len() as usize - whole.len()
    };
    // nothing, parts of the box's header, its middle, all but a byte, all of it, the switch
    let cuts = [0, 1, 7, 8, 9, 100, index / 2, index - 1, index, index + 16];
    for (i, left) in cuts.into_iter().enumerate() {
        // a full disk: the file is as it was
        let part = folder.path().join(format!("f{i}.mp4.part"));
        std::fs::write(&part, &whole).unwrap();
        let done = switch(&mut Failing::open(&part, left, false));
        if left < index + 16 {
            assert!(done.is_err(), "{left}");
            assert!(std::fs::read(&part).unwrap() == whole, "{left}");
        }

        // a crash: it opens as it is left, and recovery saves it
        let part = folder.path().join(format!("c{i}.mp4.part"));
        std::fs::write(&part, &whole).unwrap();
        let _ = switch(&mut Failing::open(&part, left, true));
        // as it is, under another name: Windows goes by the name for some files
        let as_left = folder.path().join(format!("l{i}.mp4"));
        std::fs::copy(&part, &as_left).unwrap();
        let opens = reader(&as_left).is_ok();
        assert!(opens, "{left}: does not open as left");
        assert!(same(&streams(&as_left), &wanted), "{left} as left");
        let Recovery::Kept(path) = recover(&part).unwrap() else {
            panic!("{left}: not recovered");
        };
        assert!(same(&streams(&path), &wanted), "{left} recovered");
        super::boxes::check(&path, &streams(&path));
    }
}

#[test]
fn a_damaged_file_is_left_as_it_is() {
    let _limit = super::super::time_limit(60);
    let _runtime = Runtime::start().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let original = record(folder.path(), "o.mp4", TAKE);
    let whole = std::fs::read(&original).unwrap();
    let find = |name: &[u8]| whole.windows(4).position(|w| w == name).unwrap();
    // version of the first run, its sample count, a sample size, the fragment's number, a box
    // name, the length of a sample table
    let places = [
        find(b"trun") + 4,
        find(b"trun") + 9,
        find(b"trun") + 20,
        find(b"mfhd") + 11,
        find(b"moof"),
        find(b"stsz") + 15,
    ];
    let path = folder.path().join("d.mp4");
    for place in places {
        let mut damaged = whole.clone();
        damaged[place] ^= 0x55;
        std::fs::write(&path, &damaged).unwrap();
        assert!(!switch(&mut Failing::open(&path, usize::MAX, false)).unwrap());
        assert!(std::fs::read(&path).unwrap() == damaged, "{place}");
    }
}
