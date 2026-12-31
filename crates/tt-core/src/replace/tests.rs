use std::fs::{self, File};
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;

use super::*;

const SHARE_READ: u32 = 1;

fn held(target: &Path) -> File {
    fs::write(target, "old").expect("written");
    let mut options = File::options();
    let options = options.read(true).share_mode(SHARE_READ);
    options.open(target).expect("held open")
}

fn finished(folder: &Path) -> NamedTempFile {
    let mut file = NamedTempFile::new_in(folder).expect("a temporary file");
    file.write_all(b"new").expect("written");
    file
}

#[test]
fn a_file_that_is_open_for_a_moment_is_replaced() {
    let folder = tempfile::tempdir().expect("a folder");
    let target = folder.path().join("settings.toml");
    let reader = held(&target);
    let reading = thread::spawn(move || {
        thread::sleep(Duration::from_millis(50));
        drop(reader);
    });
    replace(finished(folder.path()), &target).expect("replaced");
    reading.join().expect("read");
    assert_eq!(fs::read_to_string(&target).expect("read"), "new");
}

#[test]
fn a_file_that_stays_open_is_left_as_it_was() {
    let folder = tempfile::tempdir().expect("a folder");
    let target = folder.path().join("settings.toml");
    let reader = held(&target);
    assert!(replace(finished(folder.path()), &target).is_err());
    drop(reader);
    assert_eq!(fs::read_to_string(&target).expect("read"), "old");
    let left = fs::read_dir(folder.path()).expect("listed").count();
    assert_eq!(left, 1, "a temporary file is left");
}
