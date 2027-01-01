//! A file opened from the captures window is never written over.

use std::fs;
use std::path::PathBuf;

use tt_core::capture::Picture;

use super::{Setup, names, pixels, setup};
use crate::library::window::Request;
use crate::library::worker::Purpose;
use crate::output::worker;
use crate::preview::PreviewEvent;

fn original(rig: &Setup) -> PathBuf {
    let shots = rig.folder.path().join("shots");
    fs::create_dir_all(&shots).expect("made");
    let path = shots.join("mine.png");
    fs::write(&path, b"the original").expect("written");
    path
}

fn edit(rig: &Setup, path: PathBuf) {
    let picture = Picture::new(4, 3, vec![128; 4 * 3 * 4]).expect("a picture");
    rig.after.0.library_request(Request::Picture {
        purpose: Purpose::Edit,
        path,
        picture,
        taken: crate::library::tests::at(12, 30, 9, 0),
    });
}

fn event(rig: &Setup, event: PreviewEvent) {
    rig.after.0.preview_event(event);
    worker::pump();
}

#[test]
fn saving_writes_an_edited_copy_and_then_replaces_only_that() {
    let rig = setup(|_| {});
    let path = original(&rig);
    edit(&rig, path.clone());
    let shots = rig.folder.path().join("shots");
    event(&rig, PreviewEvent::Save);
    assert_eq!(names(&shots), ["mine (edited).png", "mine.png"]);
    event(&rig, PreviewEvent::Save);
    assert_eq!(names(&shots), ["mine (edited).png", "mine.png"]);
    assert_eq!(fs::read(&path).expect("kept"), b"the original");
    assert_eq!(pixels(&shots.join("mine (edited).png")).0, 4);
}

#[test]
fn an_edited_copy_that_is_there_already_is_not_overwritten() {
    let rig = setup(|_| {});
    let path = original(&rig);
    let shots = rig.folder.path().join("shots");
    fs::write(shots.join("mine (edited).png"), b"an earlier edit").expect("written");
    edit(&rig, path);
    event(&rig, PreviewEvent::Save);
    assert_eq!(
        names(&shots),
        ["mine (edited) (2).png", "mine (edited).png", "mine.png"]
    );
    assert_eq!(
        fs::read(shots.join("mine (edited).png")).expect("kept"),
        b"an earlier edit"
    );
}

#[test]
fn a_deleted_copy_is_written_anew_and_never_over_what_has_its_name() {
    let rig = setup(|_| {});
    let path = original(&rig);
    edit(&rig, path);
    let shots = rig.folder.path().join("shots");
    event(&rig, PreviewEvent::Save);
    let copy = shots.join("mine (edited).png");
    // renamed away in the captures window, and another file took its name
    rig.after
        .0
        .library_request(Request::Gone(vec![copy.clone()]));
    fs::write(&copy, b"another file").expect("written");
    event(&rig, PreviewEvent::Save);
    assert_eq!(fs::read(&copy).expect("kept"), b"another file");
    assert_eq!(names(&shots).len(), 3);
}

#[test]
fn copying_an_unchanged_file_writes_no_second_one() {
    let rig = setup(|options| options.auto_save = true);
    let path = original(&rig);
    edit(&rig, path);
    event(&rig, PreviewEvent::Copy);
    assert_eq!(names(&rig.folder.path().join("shots")), ["mine.png"]);
}
