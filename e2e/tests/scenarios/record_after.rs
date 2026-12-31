//! SR-E03 a GIF and SR-E04 a trimmed copy, on top of the recording helpers.

use std::fs;
use std::path::PathBuf;

use e2e::{Desk, wait_until, windows_titled};
use tt_win::input::Modifiers;
use tt_win::test_support::hold_button;
use tt_win::window_style::Point;

use crate::capture_support::*;
use crate::color_picker_support::{Scene, assert_no_modifier};
use crate::common::VK_ENTER;
use crate::record::*;

/// The number of pictures of a GIF, walked block by block to its trailer.
fn gif_pictures(bytes: &[u8]) -> Option<usize> {
    let byte = |at: usize| bytes.get(at).copied().map(usize::from);
    // the size of a colour table that `packed` announces
    let table = |packed: usize| match packed & 0x80 {
        0 => 0,
        _ => 3 << ((packed & 7) + 1),
    };
    // past the data blocks that start at `at`
    let data = |mut at: usize| {
        while byte(at)? > 0 {
            at += byte(at)? + 1;
        }
        Some(at + 1)
    };
    if !bytes.starts_with(b"GIF89a") {
        return None;
    }
    let mut at = 13 + table(byte(10)?);
    let mut pictures = 0;
    loop {
        match byte(at)? {
            0x3B => return Some(pictures),
            0x21 => at = data(at + 2)?,
            0x2C => {
                pictures += 1;
                // descriptor, its table and the code size
                at = data(at + 10 + table(byte(at + 9)?) + 1)?;
            }
            _ => return None,
        }
    }
}

#[test]
#[ignore = "uses the real desktop"]
fn sr_e03_a_gif_of_three_seconds() {
    let Some(desk) = Desk::acquire("SR-E03") else {
        return;
    };
    let scene = Scene::open();
    let app = launch_recording("SR-E03");

    start(&desk, &app, &scene);
    key(&desk, &app, Modifiers::NONE, u16::from(b'R'));
    drag(&desk, &app, scene.at(20, 20), scene.at(120, 90));
    chrome_with(&app, "rec-start");
    key(&desk, &app, Modifiers::NONE, u16::from(b'F'));
    key(&desk, &app, Modifiers::NONE, VK_ENTER);
    wait_until("the overlays to close", || overlays(&app).is_empty());
    wait_clock(&app, "00:03");
    press(&app, "rec-stop");

    let gif = || -> Vec<PathBuf> {
        let mut found = files(&app);
        found.retain(|file| file.extension().is_some_and(|e| e == "gif"));
        found
    };
    wait_until("the GIF", || gif().len() == 1);
    chrome_with(&app, "rec-card");
    let bytes = fs::read(gif().remove(0)).expect("the GIF");
    assert!(gif_pictures(&bytes).expect("a whole GIF") >= 1);
    assert_eq!(files(&app).len(), 1, "no part file is left");
    assert_log_private(&app);
    assert_no_modifier();
}

#[test]
#[ignore = "uses the real desktop"]
fn sr_e04_trim_a_recording() {
    let Some(desk) = Desk::acquire("SR-E04") else {
        return;
    };
    let scene = Scene::open();
    let app = launch_recording("SR-E04");

    record(&desk, &app, &scene);
    wait_clock(&app, "00:05");
    press(&app, "rec-stop");
    let video = one_video(&app);
    let original = fs::read(&video).expect("the video");
    let length = movie_length(&video);
    press(&app, "rec-trim");

    wait_until("the trim window", || {
        windows_titled(app.pid(), "Trim recording")
            .first()
            .is_some_and(|w| {
                w.try_element("rec-trim-save")
                    .is_some_and(|save| save.is_enabled())
            })
    });
    let window = windows_titled(app.pid(), "Trim recording").remove(0);
    window.activate(&desk);
    let middle = |id: &str| {
        let (left, top, width, height) = window.element(id).bounds().expect("on screen");
        Point {
            x: left + width / 2,
            y: top + height / 2,
        }
    };
    // the start grip to the middle of the timeline
    let from = middle("rec-trim-start");
    let to = Point {
        x: (from.x + middle("rec-trim-end").x) / 2,
        y: from.y,
    };
    point_at(&desk, from);
    let held = hold_button(&desk.session, &window.target(), from).expect("button");
    point_at(&desk, to);
    drop(held);
    window.element("rec-trim-save").invoke();

    let copy = video.with_file_name(format!(
        "{} (trimmed).mp4",
        video.file_stem().and_then(|s| s.to_str()).expect("a name")
    ));
    wait_until("the copy", || copy.is_file());
    chrome_with(&app, "rec-card");
    assert!(movie_length(&copy) < length, "shorter than {length:?}");
    assert_eq!(fs::read(&video).expect("the video"), original);
    assert_log_private(&app);
    assert_no_modifier();
}
