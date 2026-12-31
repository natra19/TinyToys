use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use tt_core::capture::Rect;
use tt_core::settings::ScreenCapture;
use tt_win::record::video::Recovery;

use super::card::{ClipEvent, Files, act};
use super::ledger::{Entry, Ledger};
use super::*;
use crate::flow::Monitor;
use crate::flow::tests::fake::rect;

#[test]
fn the_choices_come_from_the_settings_and_go_back() {
    let mut stored = ScreenCapture::default();
    let choices = Choices::of(&stored);
    assert_eq!(
        choices,
        Choices {
            format: Default::default(),
            system: true,
            microphone: false,
            clicks: true,
            countdown: 3,
        }
    );
    let changed = Choices {
        microphone: true,
        ..choices.next_countdown()
    };
    changed.store(&mut stored);
    assert_eq!(Choices::of(&stored), changed);
    assert_eq!(changed.countdown, 5);
    assert_eq!(changed.next_countdown().countdown, 0);
    assert_eq!(Settings::of(&stored).stop_key, "Win+Shift+E");
}

#[test]
fn times_sizes_and_paths_are_written_as_in_the_design() {
    assert_eq!(text::clock(Duration::from_secs(42)), "00:42");
    assert_eq!(text::clock(Duration::from_secs(3723)), "1:02:03");
    assert_eq!(text::length(Duration::from_secs(192)), "3:12");
    assert_eq!(text::size(8_808_038), "8.4 MB");
    assert_eq!(text::size(2000), "2 KB");
    assert_eq!(text::size(3 << 30), "3.0 GB");
    let path = Path::new(r"C:\Users\x\Videos\TinyToys\a.mp4");
    assert_eq!(text::short_path(path), r"Videos\TinyToys\a.mp4");
    assert_eq!(text::short_folder(path), r"Videos\TinyToys");
    assert_eq!(
        text::setup_hint(Choices::default(), true),
        "System sound on \u{b7} Microphone off \u{b7} Cursor and clicks shown"
    );
}

fn ledger(folder: &Path) -> Ledger {
    Ledger::new(folder.join("sub").join("unfinished.txt"))
}

#[test]
fn a_listed_part_is_recovered_once_and_others_are_never_touched() {
    let folder = tempfile::tempdir().expect("folder");
    let list = ledger(folder.path());
    let (a, b, c) = (
        folder.path().join("a.mp4.part"),
        folder.path().join("b.mp4.part"),
        folder.path().join("c.mp4.part"),
    );
    for part in [&a, &b, &c] {
        std::fs::write(part, b"part").expect("a file");
        list.add(part);
        // as after a crash: nothing of this process writes it
        list.done(part, true);
    }
    let found = list.recover(|part| {
        Ok(if part == a {
            Recovery::Kept(PathBuf::from("a (recovered).mp4"))
        } else if part == b {
            Recovery::Unclear
        } else {
            return Err(io::Error::other("busy"));
        })
    });
    assert_eq!(found.kept, [PathBuf::from("a (recovered).mp4")]);
    assert!(found.unclear);
    assert_eq!(list.parts(), [c], "a file not read is tried again");
}

#[test]
fn a_part_being_written_is_left_alone() {
    let folder = tempfile::tempdir().expect("folder");
    let list = ledger(folder.path());
    let part = folder.path().join("live.mp4.part");
    list.add(&part);
    let found = list.recover(|_| panic!("touched"));
    assert!(found.kept.is_empty());
    list.done(&part, false);
    assert!(list.parts().is_empty());
}

#[test]
fn an_entry_copes_with_a_recording_that_ends_before_its_part_is_known() {
    let folder = tempfile::tempdir().expect("folder");
    let list = ledger(folder.path());
    let part = folder.path().join("quick.mp4.part");
    let entry = Entry::new(list.clone());
    entry.ended(false);
    entry.started(&part);
    assert!(list.parts().is_empty());
    let entry = Entry::new(list.clone());
    entry.ended(true);
    entry.started(&part);
    assert_eq!(list.parts(), std::slice::from_ref(&part));
    let entry = Entry::new(list.clone());
    entry.started(&part);
    entry.ended(false);
    assert!(list.parts().is_empty());
}

/// A list with these lines, as a run that was killed leaves it.
fn listed(folder: &Path, lines: &[&Path]) -> Ledger {
    let list = ledger(folder);
    std::fs::create_dir_all(folder.join("sub")).expect("folder");
    let text: String = lines
        .iter()
        .map(|line| format!("{}\n", line.display()))
        .collect();
    std::fs::write(folder.join("sub").join("unfinished.txt"), text).expect("a list");
    list
}

#[test]
fn an_entry_waits_for_its_folder() {
    let folder = tempfile::tempdir().expect("folder");
    let unplugged = folder.path().join("drive").join("a.mp4.part");
    let gone = folder.path().join("b.mp4.part");
    let list = listed(folder.path(), &[&unplugged, &gone]);
    list.recover(|_| panic!("no file"));
    assert_eq!(list.parts(), [unplugged]);
}

#[test]
fn only_a_regular_part_file_of_the_list_is_handed_on() {
    let folder = tempfile::tempdir().expect("folder");
    let other = folder.path().join("video.mp4");
    let part = folder.path().join("notes.part");
    let directory = folder.path().join("folder.mp4.part");
    std::fs::write(&other, b"x").expect("a file");
    std::fs::write(&part, b"x").expect("a file");
    std::fs::create_dir(&directory).expect("a folder");
    let relative = Path::new("relative.mp4.part");
    let list = listed(folder.path(), &[&other, &part, &directory, relative]);
    list.recover(|_| panic!("touched"));
    assert!(list.parts().is_empty());
    assert!(other.exists() && part.exists() && directory.exists());
}

#[test]
fn a_list_that_cannot_be_read_is_not_written_over() {
    let folder = tempfile::tempdir().expect("folder");
    let list = listed(folder.path(), &[]);
    let file = folder.path().join("sub").join("unfinished.txt");
    let damaged = [0xFF, 0xFE, 0x00, 0xC3];
    std::fs::write(&file, damaged).expect("a list");
    let part = folder.path().join("new.mp4.part");
    list.add(&part);
    list.done(&part, false);
    assert_eq!(std::fs::read(&file).expect("still there"), damaged);
}

#[test]
fn the_list_keeps_the_newest_fifty() {
    let folder = tempfile::tempdir().expect("folder");
    let list = ledger(folder.path());
    let part = |i: u32| folder.path().join(format!("{i}.mp4.part"));
    for i in 0..53 {
        list.add(&part(i));
        list.done(&part(i), true);
    }
    let parts = list.parts();
    assert_eq!(parts.len(), 50);
    assert_eq!((parts[0].clone(), parts[49].clone()), (part(3), part(52)));
}

#[test]
fn our_own_bar_is_not_where_the_keyboard_goes_back() {
    let mut previous = None;
    windows::keep_previous(&mut previous, Some(7), Some(9));
    windows::keep_previous(&mut previous, Some(9), Some(9));
    windows::keep_previous(&mut previous, None, Some(9));
    assert_eq!(previous, Some(7));
}

fn monitor(x: i32) -> Monitor {
    monitor_at(x, 0, 1920, 1080, 96)
}

fn monitor_at(x: i32, y: i32, w: u32, h: u32, dpi: u32) -> Monitor {
    let bounds = rect(x, y, w, h);
    let taskbar = tt_core::capture::geometry::scale_px(40, (dpi * 100 + 48) / 96);
    Monitor {
        bounds,
        work: rect(x, y, w, h - taskbar),
        dpi,
    }
}

fn size(_: Monitor) -> (u32, u32) {
    (400, 56)
}

fn scaled_size(monitor: Monitor) -> (u32, u32) {
    let pct = monitor.percent();
    (
        tt_core::capture::geometry::scale_px(400, pct),
        tt_core::capture::geometry::scale_px(56, pct),
    )
}

#[test]
fn the_bar_stays_on_the_recorded_monitor_when_excludable_and_falls_back_on_old_windows() {
    let one = [monitor(0)];
    let at = |region: Rect, monitors: &[Monitor], exclude: bool| {
        place::bar(region, monitors, size, exclude).expect("a monitor")
    };
    let (below, over) = at(rect(100, 100, 800, 600), &one, true);
    assert_eq!((below, over), (rect(300, 712, 400, 56), false));
    let (above, over) = at(rect(100, 400, 800, 640), &one, true);
    assert_eq!((above.origin.y, over), (332, false));

    // Whole monitor with a second monitor present: stays inside the recorded monitor at top centre
    // when Windows can exclude it, and prefers the neighbour only when Windows cannot.
    let two = [monitor(0), monitor(1920)];
    let (inside, over) = at(rect(0, 0, 1920, 1080), &two, true);
    assert_eq!((inside, over), (rect(760, 8, 400, 56), true));
    let (other, over) = at(rect(0, 0, 1920, 1080), &two, false);
    assert!(!over && other.intersect(monitor(1920).bounds) == Some(other));

    // Single monitor, whole screen: top centre of its own work area.
    let (top, over) = at(rect(0, 0, 1920, 1080), &one, true);
    assert_eq!((top, over), (rect(760, 8, 400, 56), true));
}

#[test]
fn the_frame_draws_inside_only_the_sides_that_would_leave_the_monitor() {
    let m = monitor(0);

    // Interior region: all 4 edges outside, none intersecting the region.
    let interior = rect(100, 100, 300, 200);
    for edge in place::edges(interior, m, true).into_iter().flatten() {
        assert!(!edge.inside);
        assert!(edge.rect.intersect(interior).is_none());
        assert_eq!(edge.rect.intersect(m.bounds), Some(edge.rect));
    }

    // Whole monitor (4 sides touching): all 4 edges drawn inside the monitor and region,
    // meeting cleanly without gaps or overlapping each other.
    let whole = m.bounds;
    let whole_edges: Vec<_> = place::edges(whole, m, true).into_iter().flatten().collect();
    assert_eq!(whole_edges.len(), 4);
    for edge in &whole_edges {
        assert!(edge.inside);
        assert_eq!(edge.rect.intersect(m.bounds), Some(edge.rect));
        assert_eq!(edge.rect.intersect(whole), Some(edge.rect));
    }
    for i in 0..4 {
        for j in (i + 1)..4 {
            assert!(whole_edges[i].rect.intersect(whole_edges[j].rect).is_none());
        }
    }
    // Pre-Windows 10 2004: no inside edges are drawn for a whole monitor.
    assert!(place::edges(whole, m, false).iter().all(Option::is_none));

    // Touching one side (top only): only top edge is inside.
    let touch_top = rect(200, 0, 400, 300);
    let edges_top = place::edges(touch_top, m, true);
    let flags: Vec<bool> = edges_top.iter().map(|e| e.expect("edge").inside).collect();
    assert_eq!(flags, [true, false, false, false]);
    for edge in edges_top.into_iter().flatten() {
        assert_eq!(edge.rect.intersect(m.bounds), Some(edge.rect));
    }
    // Without exclusion, only the 3 outside edges are kept and none overlap the region.
    let old_top = place::edges(touch_top, m, false);
    assert!(old_top[0].is_none());
    for edge in old_top[1..].iter().flatten() {
        assert!(!edge.inside && edge.rect.intersect(touch_top).is_none());
    }

    // Touching two sides (left + bottom): bottom and left are inside, top and right outside.
    let touch_two = rect(0, 780, 400, 300);
    let edges_two = place::edges(touch_two, m, true);
    let flags_two: Vec<bool> = edges_two.iter().map(|e| e.expect("edge").inside).collect();
    assert_eq!(flags_two, [false, true, true, false]);
    for edge in edges_two.into_iter().flatten() {
        assert_eq!(edge.rect.intersect(m.bounds), Some(edge.rect));
    }
}

#[test]
fn frame_and_bar_handle_negative_coordinates_two_monitors_and_scales() {
    // Negative-coordinate monitor left of main and higher up.
    let left = monitor_at(-1920, -200, 1920, 1080, 96);
    let main = monitor_at(0, 0, 1920, 1080, 96);
    let both = [left, main];

    // Whole negative monitor: all 4 edges inside it, bar at top centre of left monitor.
    let edges = place::edges(left.bounds, left, true);
    for edge in edges.into_iter().flatten() {
        assert!(edge.inside);
        assert_eq!(edge.rect.intersect(left.bounds), Some(edge.rect));
    }
    let (bar_at, over) = place::bar(left.bounds, &both, size, true).expect("bar");
    assert!(over);
    assert_eq!(bar_at.intersect(left.work), Some(bar_at));
    assert_eq!(bar_at.origin, tt_core::capture::Point { x: -1160, y: -192 });

    // Area spanning two monitors: bar stays within the home monitor's work area, and every
    // edge that would leave the home monitor flips inside.
    let spanning = rect(-300, 100, 600, 400);
    let (span_bar, over) = place::bar(spanning, &both, size, true).expect("bar");
    assert!(!over);
    assert_eq!(span_bar.intersect(main.work), Some(span_bar));
    let span_edges = place::edges(spanning, main, true);
    assert_eq!(
        span_edges
            .iter()
            .map(|e| e.expect("edge").inside)
            .collect::<Vec<_>>(),
        [false, false, true, false]
    );

    // Scales: 100 %, 150 %, 200 %
    for (dpi, thickness, margin) in [(96, 4u32, 8i32), (144, 6, 12), (192, 8, 16)] {
        let m = monitor_at(0, 0, 1920, 1080, dpi);
        let edges = place::edges(m.bounds, m, true);
        let top = edges[0].expect("top").rect;
        let bottom = edges[1].expect("bottom").rect;
        let left_e = edges[2].expect("left").rect;
        let right_e = edges[3].expect("right").rect;
        assert_eq!(top.height, thickness);
        assert_eq!(bottom.height, thickness);
        assert_eq!(left_e.width, thickness);
        assert_eq!(right_e.width, thickness);
        assert_eq!(top.origin.y, 0);
        assert_eq!(bottom.bottom(), 1080);
        let (bar_at, over) = place::bar(m.bounds, &[m], scaled_size, true).expect("bar");
        assert!(over);
        assert_eq!(bar_at.origin.y, margin);
        assert_eq!(bar_at.intersect(m.work), Some(bar_at));
    }

    // Clamping a dragged bar keeps it inside its monitor's work area.
    let off = rect(-2500, -500, 400, 56);
    let clamped = place::clamp_bar(off, &both);
    assert_eq!(clamped.intersect(left.work), Some(clamped));
    assert_eq!(
        clamped.origin,
        tt_core::capture::Point { x: -1920, y: -200 }
    );
}

struct Fails(bool);

impl Files for Fails {
    fn play(&self, _: &Path) -> bool {
        !self.0
    }
    fn show_folder(&self, _: &Path) -> bool {
        !self.0
    }
    fn copy(&self) -> fn(PathBuf) -> bool {
        |_| false
    }
}

#[test]
fn the_card_goes_after_an_action_and_stays_to_say_what_failed() {
    let files: Rc<dyn Files> = Rc::new(Fails(false));
    let path = Path::new("a.mp4");
    assert_eq!(act(ClipEvent::Play, files.as_ref(), path), Ok(false));
    assert_eq!(act(ClipEvent::Folder, files.as_ref(), path), Ok(false));
    assert_eq!(act(ClipEvent::Copy, files.as_ref(), path), Ok(true));
    let files = Fails(true);
    assert_eq!(
        act(ClipEvent::Play, &files, path),
        Err("Couldn\u{2019}t open the recording.")
    );
}
