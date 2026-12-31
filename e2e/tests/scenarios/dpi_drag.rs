//! SH-13: a window dragged by its title bar to a monitor with another scale and back keeps its
//! place under the pointer, changes scale once per crossing and returns to its size.

use std::fmt::Write as _;
use std::thread;
use std::time::{Duration, Instant};

use e2e::{App, Desk, Window, evidence_dir, wait_for, wait_until, windows_of};
use tt_win::monitors::{Display, displays};
use tt_win::test_support::{hold_button, move_mouse, window_dpi};
use tt_win::window_style::{Point, Rect, cursor_position, move_window, window_rect};

use crate::common::*;

const CONVERTER_KEY: u16 = f_key(10);
/// How far, in logical pixels, the grabbed point may stray from the pointer.
const SLACK: f64 = 30.0;
/// How many steps of the pointer the window may be behind: the move loop takes its time.
const LAG: usize = 4;

#[derive(Clone, Copy, PartialEq)]
struct Sample {
    /// How many steps the pointer had taken.
    step: usize,
    cursor: Point,
    rect: Rect,
    dpi: u32,
}

impl Sample {
    fn take(window: isize, step: usize) -> Self {
        loop {
            let dpi = window_dpi(window);
            let rect = window_rect(window).expect("window rect");
            let cursor = cursor_position().expect("cursor");
            if window_dpi(window) == dpi {
                return Self {
                    step,
                    cursor,
                    rect,
                    dpi,
                };
            }
        }
    }

    /// Where `pointer` is within the window, in logical pixels.
    fn grip(&self, pointer: Point) -> (f64, f64) {
        let logical = |d: i32| f64::from(d) * 96.0 / f64::from(self.dpi);
        (
            logical(pointer.x - self.rect.x),
            logical(pointer.y - self.rect.y),
        )
    }
}

/// Watches the window for `time` and keeps every change.
fn watch(window: isize, step: usize, time: Duration, samples: &mut Vec<Sample>) {
    let start = Instant::now();
    while start.elapsed() < time {
        let now = Sample::take(window, step);
        if samples.last() != Some(&now) {
            samples.push(now);
        }
        thread::sleep(Duration::from_millis(1));
    }
}

struct Pace {
    name: &'static str,
    step: i32,
    pause: Duration,
}

const SLOW: Pace = Pace {
    name: "slow",
    step: 10,
    pause: Duration::from_millis(12),
};
const FAST: Pace = Pace {
    name: "fast",
    step: 90,
    pause: Duration::from_millis(10),
};

struct Crossing {
    dpi_changes: usize,
    jumps: usize,
    worst: f64,
}

/// `path` holds where the pointer was at each step. A window that moved has to be where one
/// of its latest steps puts it; one that did not move yet is only behind.
fn judge(samples: &[Sample], path: &[Point]) -> Crossing {
    let (x0, y0) = samples[0].grip(path[0]);
    let mut jumps = 0;
    let mut worst: f64 = 0.0;
    let mut off = false;
    for pair in samples.windows(2) {
        let sample = &pair[1];
        if sample.rect == pair[0].rect {
            continue;
        }
        let error = path[sample.step.saturating_sub(LAG)..=sample.step]
            .iter()
            .map(|&pointer| {
                let (x, y) = sample.grip(pointer);
                (x - x0).abs().max((y - y0).abs())
            })
            .fold(f64::INFINITY, f64::min);
        worst = worst.max(error);
        jumps += usize::from(error > SLACK && !off);
        off = error > SLACK;
    }
    Crossing {
        dpi_changes: samples.windows(2).filter(|p| p[0].dpi != p[1].dpi).count(),
        jumps,
        worst,
    }
}

/// Drags the title bar by `by` and lets go.
fn drag(desk: &Desk, window: &Window, by: Point, pace: &Pace) -> (Vec<Sample>, Vec<Point>) {
    let handle = window.handle();
    window.activate(desk);
    let rect = window_rect(handle).expect("window rect");
    let from = Point {
        x: rect.x + rect.width / 4,
        y: rect.y + 15 * window_dpi(handle) as i32 / 96,
    };
    let held = hold_button(&desk.session, &window.target(), from).expect("button down");
    let mut samples = Vec::new();
    let mut path = vec![from];
    watch(handle, 0, Duration::from_millis(100), &mut samples);
    let steps = (by.x.abs().max(by.y.abs()) / pace.step).max(1);
    for step in 1..=steps {
        let to = Point {
            x: from.x + by.x * step / steps,
            y: from.y + by.y * step / steps,
        };
        move_mouse(&desk.session, to).expect("drag");
        path.push(to);
        watch(handle, path.len() - 1, pace.pause, &mut samples);
    }
    let last = path.len() - 1;
    watch(handle, last, Duration::from_millis(300), &mut samples);
    drop(held);
    watch(handle, last, Duration::from_millis(300), &mut samples);
    (samples, path)
}

/// Drags from `home` to `away` and back; gives a line for each thing that was wrong.
fn round_trip(
    desk: &Desk,
    window: &Window,
    what: &str,
    (home, away): (&Display, &Display),
    pace: &Pace,
) -> Vec<String> {
    let handle = window.handle();
    let area = home.monitor.work;
    let rect = window_rect(handle).expect("window rect");
    let start = Rect {
        x: area.x + (area.width - rect.width) / 2,
        y: area.y + 100,
        ..rect
    };
    move_window(handle, start).expect("window on the first monitor");
    wait_until("the window to have that monitor's scale", || {
        window_dpi(handle) == home.monitor.dpi
    });
    thread::sleep(Duration::from_millis(300));
    let before = window_rect(handle).expect("window rect");
    let centre = |d: &Display| {
        let b = d.monitor.bounds;
        (b.x + b.width / 2, b.y + b.height / 2)
    };
    let by = Point {
        x: centre(away).0 - centre(home).0,
        y: centre(away).1 - centre(home).1,
    };
    let mut wrong = Vec::new();
    let mut log = String::from("leg,cursor_x,cursor_y,x,y,width,height,dpi\n");
    for (leg, by, dpi) in [
        ("there", by, away.monitor.dpi),
        ("back", Point { x: -by.x, y: -by.y }, home.monitor.dpi),
    ] {
        let (samples, path) = drag(desk, window, by, pace);
        for s in &samples {
            let (c, r) = (s.cursor, s.rect);
            let _ = writeln!(
                log,
                "{leg},{},{},{},{},{},{},{}",
                c.x, c.y, r.x, r.y, r.width, r.height, s.dpi
            );
        }
        let found = judge(&samples, &path);
        let end = samples.last().expect("samples");
        let line = format!(
            "{what} {} {leg}: {} DPI changes, {} jumps, worst {:.0} px, ends {}x{} at {} dpi",
            pace.name,
            found.dpi_changes,
            found.jumps,
            found.worst,
            end.rect.width,
            end.rect.height,
            end.dpi
        );
        println!("{line}");
        if found.dpi_changes != 1 || found.jumps != 0 || end.dpi != dpi {
            wrong.push(line);
        }
    }
    let after = window_rect(handle).expect("window rect");
    let line = format!(
        "{what} {}: size {}x{} before, {}x{} after",
        pace.name, before.width, before.height, after.width, after.height
    );
    println!("{line}");
    if (after.width - before.width).abs() > 2 || (after.height - before.height).abs() > 2 {
        wrong.push(line);
    }
    let folder = evidence_dir();
    if std::fs::create_dir_all(&folder).is_ok() {
        let _ = std::fs::write(folder.join(format!("SH-13-{what}-{}.csv", pace.name)), log);
    }
    wrong
}

/// Puts the pointer back where it was, however the scenario ends.
struct PointerHome<'a>(&'a Desk, Point);

impl Drop for PointerHome<'_> {
    fn drop(&mut self) {
        // refused while a person is using the mouse, which then stays theirs
        let _ = move_mouse(&self.0.session, self.1);
    }
}

/// The primary monitor and one with another scale that shares an edge with it.
fn pair() -> Option<(Display, Display)> {
    let all = displays().ok()?;
    let home = all.iter().find(|d| d.primary)?.clone();
    let a = home.monitor.bounds;
    let away = all.iter().find(|d| {
        let b = d.monitor.bounds;
        d.monitor.dpi != home.monitor.dpi
            && ((a.x == b.x && (a.y == b.y + b.height || b.y == a.y + a.height))
                || (a.y == b.y && (a.x == b.x + b.width || b.x == a.x + a.width)))
    })?;
    Some((home.clone(), away.clone()))
}

#[test]
#[ignore = "uses the real desktop"]
fn sh13_drag_to_a_monitor_with_another_scale() {
    let Some(desk) = Desk::acquire("SH-13") else {
        return;
    };
    let Some((home, away)) = pair() else {
        desk.skip("NOT VERIFIED: no two aligned monitors with different DPI");
        return;
    };
    let _pointer = PointerHome(&desk, cursor_position().expect("cursor"));
    let settings = format!(
        "{SETTINGS}{NO_SHELL_HOTKEYS}\n[converter]\nopen_hotkey = \"Ctrl+Alt+Shift+F10\"\n"
    );
    let app = App::launch("SH-13", &settings);
    let main = app.open_settings();
    let mut wrong = round_trip(&desk, &main, "settings", (&home, &away), &SLOW);
    wrong.extend(round_trip(&desk, &main, "settings", (&home, &away), &FAST));
    main.press(&desk, CHORD, CONVERTER_KEY);
    let converter = wait_for("the Converter", || {
        windows_of(app.pid())
            .into_iter()
            .find(|w| w.title() == "Converter" && w.target().is_foreground())
    });
    wrong.extend(round_trip(
        &desk,
        &converter,
        "converter",
        (&home, &away),
        &SLOW,
    ));
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}
