use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::Arc;
use std::sync::Barrier;
use std::thread;

use super::*;
use crate::imaging;

/// Corners red, green, blue and half transparent white on a grey ground.
pub(crate) fn corners(width: u32, height: u32) -> Picture {
    let mut bgra = [40, 40, 40, 255].repeat((width * height) as usize);
    let mut set = |x: u32, y: u32, value: [u8; 4]| {
        let at = ((y * width + x) * 4) as usize;
        bgra[at..at + 4].copy_from_slice(&value);
    };
    set(0, 0, [0, 0, 255, 255]);
    set(width - 1, 0, [0, 255, 0, 255]);
    set(0, height - 1, [255, 0, 0, 255]);
    set(width - 1, height - 1, [255, 255, 255, 128]);
    Picture::new(width, height, bgra).expect("size")
}

fn save(folder: &Path, name: &str) -> io::Result<PathBuf> {
    let picture = corners(3, 2);
    save_new(folder, name, 3, 2, |bands| bands.write(picture.bgra()))
}

fn entries(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .expect("lists")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

const NAME: &str = "Screenshot 2026-12-29 14-20-05.png";
const SECOND: &str = "Screenshot 2026-12-29 14-20-05 (2).png";

#[test]
fn a_png_holds_the_pixels_in_their_places() {
    let picture = corners(5, 4);
    let decoded = imaging::decode(&encode_picture(&picture).expect("encodes")).expect("decodes");
    assert_eq!((decoded.width, decoded.height), (5, 4));
    assert_eq!(decoded.bgra, picture.bgra());
}

#[test]
fn bands_of_any_height_make_the_same_picture() {
    let picture = corners(7, 9);
    let banded = encode(7, 9, |bands| {
        picture
            .bgra()
            .chunks(7 * 4 * 4)
            .try_for_each(|band| bands.write(band))
    })
    .expect("encodes");
    assert_eq!(
        imaging::decode(&banded).expect("decodes").bgra,
        picture.bgra()
    );
}

#[test]
fn too_few_too_many_and_part_rows_fail() {
    let row = [0_u8; 8];
    assert!(encode(2, 2, |b| b.write(&row)).is_err());
    assert!(encode(2, 1, |b| b.write(&row).and_then(|()| b.write(&row))).is_err());
    assert!(encode(2, 1, |b| b.write(&row[..4])).is_err());
    assert!(encode(0, 1, |_| Ok(())).is_err());
}

#[test]
fn a_taken_name_gets_a_number_and_nothing_is_replaced() {
    let dir = tempfile::tempdir().expect("folder");
    let folder = dir.path().join("made on first use");
    let first = save(&folder, NAME).expect("saves");
    fs::write(&first, b"mine").expect("writes");
    let second = save(&folder, NAME).expect("saves");
    assert_eq!(second, folder.join(SECOND));
    assert_eq!(fs::read(&first).expect("reads"), b"mine");
    assert_eq!(entries(&folder), [SECOND, NAME]);
}

#[test]
fn racing_saves_each_get_their_own_file() {
    let dir = tempfile::tempdir().expect("folder");
    let gate = Arc::new(Barrier::new(8));
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let (folder, gate) = (dir.path().to_owned(), Arc::clone(&gate));
            thread::spawn(move || {
                let picture = corners(64, 64);
                save_new(&folder, NAME, 64, 64, |bands| {
                    // All have written nothing yet; all rename at about the same time.
                    gate.wait();
                    bands.write(picture.bgra())
                })
                .expect("saves")
            })
        })
        .collect();
    let mut paths: Vec<_> = threads
        .into_iter()
        .map(|t| t.join().expect("ran"))
        .collect();
    paths.sort();
    paths.dedup();
    assert_eq!(paths.len(), 8);
    assert_eq!(entries(dir.path()).len(), 8);
}

#[test]
fn a_failed_save_leaves_nothing() {
    let dir = tempfile::tempdir().expect("folder");
    let failed = save_new(dir.path(), NAME, 3, 2, |bands| {
        bands.write(&[0; 12])?;
        Err(io::ErrorKind::StorageFull.into())
    });
    assert_eq!(
        failed.expect_err("fails").kind(),
        io::ErrorKind::StorageFull
    );
    assert!(entries(dir.path()).is_empty());
}

/// Denies everyone the right to add to a folder until dropped.
struct Denied<'a>(&'a Path);

impl Denied<'_> {
    fn icacls(folder: &Path, arguments: &[&str]) {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let done = Command::new("icacls")
            .arg(folder)
            .args(arguments)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .expect("icacls runs");
        assert!(done.status.success());
    }
}

impl Drop for Denied<'_> {
    fn drop(&mut self) {
        Self::icacls(self.0, &["/remove:d", "*S-1-1-0"]);
    }
}

#[test]
fn a_folder_that_refuses_writing_is_reported() {
    let dir = tempfile::tempdir().expect("folder");
    Denied::icacls(dir.path(), &["/deny", "*S-1-1-0:(WD,AD)"]);
    let denied = Denied(dir.path());
    let failed = save(denied.0, NAME).expect_err("fails");
    assert_eq!(failed.kind(), io::ErrorKind::PermissionDenied);
    assert!(entries(denied.0).is_empty());
}

#[test]
fn a_folder_that_is_a_file_is_reported() {
    let file = tempfile::NamedTempFile::new().expect("file");
    assert!(save(file.path(), NAME).is_err());
}

#[test]
fn long_and_vietnamese_paths_work() {
    let dir = tempfile::tempdir().expect("folder");
    let mut folder = dir.path().join("Ảnh chụp màn hình Đà Nẵng 🌧");
    for _ in 0..4 {
        folder = folder.join(
            "một thư mục có tên khá dài để vượt giới hạn "
                .repeat(2)
                .trim_end(),
        );
    }
    assert!(folder.as_os_str().len() > 300);
    let first = save(&folder, NAME).expect("saves");
    let second = save(&folder, NAME).expect("saves again");
    assert!(first.is_file() && second.is_file());
    assert_eq!(second, folder.join(SECOND));
}

/// A screenshot-like long picture, in the bands the spec names.
#[test]
#[ignore = "takes several seconds; run by hand for the numbers"]
fn a_long_picture_is_saved_in_bands() {
    let dir = tempfile::tempdir().expect("folder");
    let band: Vec<u8> = (0..1920 * 1024)
        .flat_map(|i: u32| {
            let grey = if (i / 7 + i / 1920 / 11).is_multiple_of(5) {
                30
            } else {
                245
            };
            [grey, grey, grey, 255]
        })
        .collect();
    let start = std::time::Instant::now();
    let path = save_new(dir.path(), NAME, 1920, 30_000, |bands| {
        let mut left = 30_000_usize;
        while left > 0 {
            let rows = left.min(1024);
            bands.write(&band[..rows * 1920 * 4])?;
            left -= rows;
        }
        Ok(())
    })
    .expect("saves");
    println!(
        "{:?}, {} bytes",
        start.elapsed(),
        fs::metadata(path).expect("there").len()
    );
}

#[test]
fn a_png_that_cannot_grow_fails_instead_of_aborting() {
    let picture = corners(64, 64);
    let error =
        encode_within(40, 64, 64, |bands| bands.write(picture.bgra())).expect_err("over the limit");
    assert_eq!(error.kind(), io::ErrorKind::OutOfMemory);
}
