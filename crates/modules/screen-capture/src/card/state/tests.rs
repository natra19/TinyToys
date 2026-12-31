use std::time::Duration;

use tt_win::image_clip::Copied;

use super::*;

const SEC: Duration = Duration::from_secs(1);

#[test]
fn hides_after_six_seconds() {
    let mut hide = Hide::shown(Duration::ZERO);
    assert_eq!(hide.poll(false, 5 * SEC), Next::Wait(SEC));
    assert_eq!(hide.poll(false, 6 * SEC), Next::Hide);
}

#[test]
fn stays_while_hovered_and_gets_six_seconds_after() {
    let mut hide = Hide::shown(Duration::ZERO);
    hide.hover(true, 2 * SEC);
    assert_eq!(hide.poll(false, 20 * SEC), Next::Wait(STAYS));
    hide.hover(false, 30 * SEC);
    assert_eq!(hide.poll(false, 35 * SEC), Next::Wait(SEC));
    assert_eq!(hide.poll(false, 36 * SEC), Next::Hide);
}

#[test]
fn stays_while_focused() {
    let mut hide = Hide::shown(Duration::ZERO);
    assert_eq!(hide.poll(true, 6 * SEC), Next::Wait(STAYS));
    assert_eq!(hide.poll(false, 11 * SEC), Next::Wait(SEC));
    assert_eq!(hide.poll(false, 12 * SEC), Next::Hide);
}

#[test]
fn copied_and_saved_say_so() {
    let copied = content(Outcome {
        copied: Some(Copied::PngAndBitmap),
        ..Outcome::default()
    });
    assert_eq!(
        (copied.headline, copied.ok, copied.show_copy),
        ("Copied", true, false)
    );
    assert_eq!(copied.error, "");
    let saved = content(Outcome {
        saved: true,
        ..Outcome::default()
    });
    assert_eq!((saved.headline, saved.show_copy), ("Saved", true));
}

#[test]
fn a_full_disk_offers_another_folder_and_mentions_the_clipboard_only_when_true() {
    let failed = Outcome {
        copied: Some(Copied::PngAndBitmap),
        save_failed: Some(Failure::DiskFull),
        ..Outcome::default()
    };
    let shown = content(failed);
    assert_eq!(shown.headline, "Not saved");
    assert_eq!(
        shown.error,
        "Not saved: the disk is full. The picture is still on the clipboard."
    );
    assert!(shown.save_failed && !shown.ok);
    let not_copied = content(Outcome {
        copied: None,
        save_failed: Some(Failure::Folder),
        ..failed
    });
    assert_eq!(not_copied.error, "Not saved: can’t write to that folder.");
}

#[test]
fn a_busy_clipboard_keeps_the_copy_button() {
    let shown = content(Outcome {
        copy_failed: Some(Failure::ClipboardBusy),
        ..Outcome::default()
    });
    assert_eq!((shown.headline, shown.show_copy), ("Not copied", true));
    assert_eq!(shown.error, "Clipboard is busy. Try again.");
}

#[test]
fn a_very_large_picture_is_noted() {
    let shown = content(Outcome {
        copied: Some(Copied::PngOnly),
        ..Outcome::default()
    });
    assert_eq!(shown.note, PNG_ONLY);
    assert!(shown.ok);
}

fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
    Rect {
        origin: Point { x, y },
        width,
        height,
    }
}

fn assert_inside_work(at: Point, size: (u32, u32), work: Rect, dpi: u32) {
    let percent = (dpi * 100 + 48) / 96;
    let margin = i64::from(tt_core::capture::geometry::scale_px(MARGIN, percent));
    let left = i64::from(at.x);
    let top = i64::from(at.y);
    let right = left + i64::from(size.0);
    let bottom = top + i64::from(size.1);
    assert!(
        left >= work.left() && right <= work.right(),
        "x out: {at:?} {size:?} in {work:?}"
    );
    assert!(
        top >= work.top() && bottom <= work.bottom(),
        "y out: {at:?} {size:?} in {work:?}"
    );
    if i64::from(size.0) + 2 * margin <= i64::from(work.width) {
        assert_eq!(right, work.right() - margin);
    }
    if i64::from(size.1) + 2 * margin <= i64::from(work.height) {
        assert!(bottom <= work.bottom() - margin && top >= work.top() + margin);
    }
}

#[test]
fn corner_stays_inside_work_area_across_scales_100_to_200() {
    for dpi in [96, 120, 144, 168, 192] {
        let work = rect(0, 0, 1920, 1020);
        let size = physical_size((CARD_WIDTH, 260.0), dpi);
        let at = corner_place(work, dpi, size, 0);
        assert_inside_work(at, size, work, dpi);
    }
}

#[test]
fn corner_stays_inside_second_monitor_both_scale_directions_and_negative_coords() {
    // Primary 100% -> secondary 150% on the right
    let right_150 = rect(1920, 0, 2560, 1380);
    let size_150 = physical_size((CARD_WIDTH, 260.0), 144);
    assert_inside_work(
        corner_place(right_150, 144, size_150, 0),
        size_150,
        right_150,
        144,
    );

    // Primary 175% -> secondary 100% on the left and higher (negative coordinates)
    let left_100 = rect(-1920, -240, 1920, 1040);
    let size_100 = physical_size((CARD_WIDTH, 260.0), 96);
    let at = corner_place(left_100, 96, size_100, 0);
    assert_inside_work(at, size_100, left_100, 96);
    assert!(at.x < 0);

    // Secondary 200% on the left (negative coordinates)
    let left_200 = rect(-3840, -100, 3840, 2060);
    let size_200 = physical_size((CARD_WIDTH, 260.0), 192);
    assert_inside_work(
        corner_place(left_200, 192, size_200, 0),
        size_200,
        left_200,
        192,
    );
}

#[test]
fn corner_respects_taskbar_on_each_side() {
    let cases = [
        ("bottom", rect(0, 0, 1920, 1032)),
        ("top", rect(0, 48, 1920, 1032)),
        ("left", rect(64, 0, 1856, 1080)),
        ("right", rect(0, 0, 1856, 1080)),
    ];
    for (side, work) in cases {
        for dpi in [96, 144, 168] {
            let size = physical_size((CARD_WIDTH, 260.0), dpi);
            let at = corner_place(work, dpi, size, 0);
            assert_inside_work(at, size, work, dpi);
            assert!(
                i64::from(at.x) + i64::from(size.0) <= work.right()
                    && i64::from(at.y) + i64::from(size.1) <= work.bottom(),
                "taskbar {side} dpi {dpi}"
            );
        }
    }
}

#[test]
fn small_work_area_shrinks_picture_before_clipping_buttons() {
    // 1366x768 at 125% (dpi 120), work area 1366x718 (~574 logical px), with a GIF window
    // taking 220 physical px below and a tall error+warnings card (chrome 300 logical px).
    let work_125 = rect(0, 0, 1366, 718);
    let h_125 = picture_height(work_125, 120, 300.0 + PICTURE_HEIGHT, PICTURE_HEIGHT, 220);
    assert!(
        (MIN_PICTURE_HEIGHT..PICTURE_HEIGHT).contains(&h_125),
        "h={h_125}"
    );
    let total_125 = physical_size((CARD_WIDTH, 300.0 + h_125), 120);
    let at_125 = corner_place(work_125, 120, total_125, 220);
    assert_inside_work(at_125, total_125, work_125, 120);

    // 1920x1080 at 175% (dpi 168), work area 1920x1010 (~577 logical px), with tall card + above.
    let work_175 = rect(0, 0, 1920, 1010);
    let h_175 = picture_height(work_175, 168, 360.0 + PICTURE_HEIGHT, PICTURE_HEIGHT, 260);
    assert!(h_175 < PICTURE_HEIGHT, "h={h_175}");
    let total_175 = physical_size((CARD_WIDTH, 360.0 + h_175), 168);
    let at_175 = corner_place(work_175, 168, total_175, 260);
    assert_inside_work(at_175, total_175, work_175, 168);

    // Plenty of room keeps the full 144 px picture.
    let big = rect(0, 0, 1920, 1040);
    assert_eq!(
        picture_height(big, 96, 260.0, PICTURE_HEIGHT, 0),
        PICTURE_HEIGHT
    );
}
