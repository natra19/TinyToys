//! SR-E07 (criterion SR-05): the pictures of a recorded test window are its colours and a
//! ring where it was clicked; no countdown, frame, bar or card is in any of them.

use std::sync::atomic::AtomicBool;

use e2e::{Desk, wait_until};
use tt_win::focus::Target;
use tt_win::input::Modifiers;
use tt_win::monitors::displays;
use tt_win::record::read::{Picture, Preview};
use tt_win::test_support::{click, move_mouse};
use tt_win::window_style::Point;

use crate::capture_scroll_window::Form;
use crate::capture_support::*;
use crate::color_picker_support::assert_no_modifier;
use crate::common::VK_ENTER;
use crate::record::*;

const WIDTH: i32 = 320;
const HEIGHT: i32 = 240;
const BLUE: (u8, u8, u8) = (40, 90, 200);
const GREEN: (u8, u8, u8) = (30, 150, 80);
/// Round the middle: the pointer and the ring are drawn there.
const POINTER: i32 = 64;

const SCRIPT: &str = r#"
param([string]$Dir, [int]$X, [int]$Y)
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Name Dpi -Namespace Test -MemberDefinition '[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();'
[void][Test.Dpi]::SetProcessDPIAware()
$form = New-Object System.Windows.Forms.Form
$form.Text = 'tt-script-window'
$form.FormBorderStyle = 'None'
$form.StartPosition = 'Manual'
$form.AutoScaleMode = 'None'
$form.TopMost = $true
$form.Location = New-Object System.Drawing.Point $X, $Y
$form.ClientSize = New-Object System.Drawing.Size 320, 240
$form.BackColor = [System.Drawing.Color]::FromArgb(40, 90, 200)
$command = Join-Path $Dir 'offset.txt'
$timer = New-Object System.Windows.Forms.Timer
$timer.Interval = 50
$timer.add_Tick({
  if (Test-Path $command) {
    Remove-Item $command
    $form.BackColor = [System.Drawing.Color]::FromArgb(30, 150, 80)
  }
})
$timer.Start()
$form.add_Shown({ Set-Content (Join-Path $Dir 'window.txt') $form.Handle.ToInt64() })
[System.Windows.Forms.Application]::Run($form)
"#;

fn near(a: (u8, u8, u8), b: (u8, u8, u8)) -> bool {
    a.0.abs_diff(b.0) < 36 && a.1.abs_diff(b.1) < 36 && a.2.abs_diff(b.2) < 36
}

/// The first pixel that is neither colour of the window, the pointer's disc left out; one
/// pixel in from the edges, where the frame would show first.
fn foreign_pixel(picture: &Picture) -> Option<(i32, i32, (u8, u8, u8))> {
    for y in 1..HEIGHT - 1 {
        for x in 1..WIDTH - 1 {
            let (dx, dy) = (x - WIDTH / 2, y - HEIGHT / 2);
            if dx * dx + dy * dy <= POINTER * POINTER {
                continue;
            }
            let pixel = at(picture, x, y);
            if !near(pixel, BLUE) && !near(pixel, GREEN) {
                return Some((x, y, pixel));
            }
        }
    }
    None
}

fn at(picture: &Picture, x: i32, y: i32) -> (u8, u8, u8) {
    let at = ((y * WIDTH + x) * 4) as usize;
    let p = &picture.rgba[at..at + 3];
    (p[0], p[1], p[2])
}

/// Pixels of the ring's yellow at its distance from the click (radius 18, 4 wide).
fn ring_pixels(picture: &Picture) -> usize {
    let mut found = 0;
    for y in HEIGHT / 2 - 20..HEIGHT / 2 + 20 {
        for x in WIDTH / 2 - 20..WIDTH / 2 + 20 {
            let (dx, dy) = (x - WIDTH / 2, y - HEIGHT / 2);
            let distance = dx * dx + dy * dy;
            let (r, g, b) = at(picture, x, y);
            if (13 * 13..=19 * 19).contains(&distance) && r > 170 && g > 130 && b < 120 {
                found += 1;
            }
        }
    }
    found
}

#[test]
#[ignore = "uses the real desktop"]
fn sr_e07_frames_and_click_ring() {
    let Some(desk) = Desk::acquire("SR-E07") else {
        return;
    };
    let monitors = displays().expect("monitors");
    let work = monitors
        .iter()
        .find(|d| d.primary)
        .expect("a primary")
        .monitor
        .work;
    // room around it for the frame and the bar
    let origin = Point {
        x: work.x + 80,
        y: work.y + (work.height - HEIGHT) / 2,
    };
    let form = Form::open(SCRIPT, origin, &[]);
    // after the window, so that a failure ends the app, and its recording, first
    let app = launch_counting_down("SR-E07", 3);
    let inside = |x: i32, y: i32| Point {
        x: origin.x + x,
        y: origin.y + y,
    };
    let target = Target::from_window(form.window).expect("the test window");
    let front = || {
        wait_until("the recorded window in front", || {
            if target.activate() {
                return true;
            }
            let _ = move_mouse(&desk.session, inside(WIDTH / 2, HEIGHT / 2));
            target.activate()
        });
    };

    front();
    tt_win::input::wait_modifiers_released(e2e::TIMEOUT).expect("modifiers");
    tt_win::test_support::chord(&desk.session, &target, crate::common::CHORD, CAPTURE_KEY)
        .expect("hotkey");
    key(&desk, &app, Modifiers::NONE, u16::from(b'R'));
    drag(&desk, &app, inside(0, 0), inside(WIDTH - 1, HEIGHT - 1));
    chrome_with(&app, "rec-start");
    key(&desk, &app, Modifiers::NONE, VK_ENTER);
    // during the countdown: the pointer out of the corners
    point_at(&desk, inside(WIDTH / 2, HEIGHT / 2));
    wait_until("the overlays to close", || overlays(&app).is_empty());

    wait_clock(&app, "00:02");
    form.command("green");
    wait_clock(&app, "00:03");
    front();
    click(&desk.session, &target, inside(WIDTH / 2, HEIGHT / 2)).expect("click");
    wait_clock(&app, "00:05");
    press(&app, "rec-stop");

    let video = one_video(&app);
    chrome_with(&app, "rec-card");
    let cancel = AtomicBool::new(false);
    let size = (WIDTH as u32, HEIGHT as u32);
    let temp = app.data_dir().join("frames-temp");
    let mut preview = Preview::open(&video, &temp, size, &cancel).expect("the video opens");
    assert_eq!((preview.info().width, preview.info().height), size);
    let (mut frames, mut blue, mut green, mut ring) = (0, false, false, 0);
    while let Some(picture) = preview.next(&cancel).expect("a picture") {
        assert_eq!(foreign_pixel(&picture), None, "picture {frames}");
        let corner = at(&picture, 20, 20);
        blue |= near(corner, BLUE);
        green |= near(corner, GREEN);
        ring = ring.max(ring_pixels(&picture));
        frames += 1;
    }
    assert!(blue && green, "both colours, in {frames} pictures");
    assert!(ring > 100, "no click ring: at most {ring} pixels of it");
    assert_log_private(&app);
    assert_no_modifier();
}
