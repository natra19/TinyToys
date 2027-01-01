//! The setup bar, the countdown, the bar and frame of a recording and its card, in every state.

use std::path::PathBuf;
use std::time::Duration;

use super::*;
use crate::native::OnScreen;
use crate::record::Choices;
use crate::record::card::{Clip, fill};
use crate::record::place;
use crate::record::session::{Face, Phase, Saved};
use crate::record::text;
use crate::record::windows::{COUNTDOWN_HINT, set_face};
use crate::shot::Place;
use crate::ui::{
    RecordBarWindow, RecordCardWindow, RecordEdgeWindow, RecordSetupWindow, ScrollEdgeWindow,
};

fn face(phase: Phase) -> Face {
    Face {
        phase,
        asking: false,
        time: "00:42".to_owned(),
        system: true,
        microphone: false,
        sound_label: "System sound on, microphone off".to_owned(),
        hint: String::new(),
        footer: "Stop  Win+Shift+E".to_owned(),
        pause_tip: "Pause  Alt+Shift+E".to_owned(),
        stop_tip: "Stop  Win+Shift+E".to_owned(),
        discard_tip: "Discard recording  Ctrl+Alt+Shift+D".to_owned(),
    }
}

fn bars() -> Vec<Face> {
    vec![
        Face {
            footer: String::new(),
            ..face(Phase::Starting)
        },
        face(Phase::Recording),
        Face {
            time: "1:02:03".to_owned(),
            microphone: true,
            ..face(Phase::Paused)
        },
        Face {
            footer: String::new(),
            ..face(Phase::Saving)
        },
        Face {
            asking: true,
            footer: "The recording goes on until you choose.".to_owned(),
            ..face(Phase::Recording)
        },
        Face {
            system: false,
            hint: format!("{} \u{b7} {}", text::SYSTEM_LOST, text::MICROPHONE_LOST),
            ..face(Phase::Recording)
        },
        Face {
            hint: text::WASHED_OUT.to_owned(),
            ..face(Phase::Recording)
        },
        Face {
            hint: text::DROPPED.to_owned(),
            ..face(Phase::Recording)
        },
    ]
}

/// Lays a component out once, off the picture: what it wants before that can be stale.
fn settle<T: ComponentHandle>(stage: &mut Stage, component: &T) {
    component.show().expect("shown");
    let screen = stage.last.borrow().clone().expect("a window");
    let scale_factor = stage.scale;
    screen.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor });
    screen.set_size(PhysicalSize::new(WIDTH, HEIGHT));
    slint::platform::update_timers_and_animations();
    let mut scratch = vec![Rgb8Pixel::default(); (WIDTH * HEIGHT) as usize];
    screen.request_redraw();
    screen.draw_if_needed(|renderer| {
        renderer.render(&mut scratch, WIDTH as usize);
    });
    component.hide().expect("hidden");
}

fn setup_and_countdown(stage: &mut Stage) {
    let monitor = stage.monitor();
    let strip = Strip {
        mode: Mode::Record,
        monitor,
        avoid: None,
        has_last: true,
        show_settings: true,
    };
    let window = themed!(stage, StripWindow);
    set_strip(&window, &strip);
    let size = natural!(stage, window);
    stage.lay(&window, place_strip(&strip, size));
    let defaults = Choices::default();
    let off = Choices {
        format: Default::default(),
        system: false,
        microphone: true,
        clicks: false,
        countdown: 0,
    };
    for (i, choices) in [defaults, off].into_iter().enumerate() {
        let window = themed!(stage, RecordSetupWindow);
        set_setup(&window, choices, true);
        let size = natural!(stage, window);
        stage.lay(&window, rect(20, 130 + 130 * i as i32, size.0, size.1));
    }
    let toolbar = themed!(stage, SelectionWindow);
    let size = natural!(stage, toolbar);
    stage.lay(&toolbar, rect(20, 400, size.0, size.1));
    let countdown = themed!(stage, CountdownWindow);
    countdown.set_spoken("Recording in".into());
    crate::countdown::paint(&countdown, 3, COUNTDOWN_HINT, monitor.dpi, &stage.theme);
    let size = natural!(stage, countdown);
    stage.lay(&countdown, rect(540, 520, size.0, size.1));
}

/// Two columns at 100 %; one, over two pictures, where the bars are wider.
fn bar_states(stage: &mut Stage, percent: u32) {
    let mut faces: Vec<(Face, &str)> = bars().into_iter().map(|f| (f, "")).collect();
    faces.push((face(Phase::Recording), "Pause  Alt+Shift+E"));
    faces.push((
        Face {
            footer: "Click Stop to finish.".to_owned(),
            ..face(Phase::Recording)
        },
        "",
    ));
    let columns = if percent > 100 { 1 } else { 2 };
    let per_picture = if percent > 100 { 6 } else { faces.len() };
    for (page, faces) in faces.chunks(per_picture).enumerate() {
        stage.clear();
        for (i, (face, tip)) in faces.iter().enumerate() {
            let window = themed!(stage, RecordBarWindow);
            set_face(&window, face);
            window.set_tip((*tip).into());
            settle(stage, &window);
            let size = natural!(stage, window);
            let (column, row) = (i as i32 % columns, i as i32 / columns);
            stage.lay(
                &window,
                rect(20 + 640 * column, 20 + 130 * row, size.0, size.1),
            );
        }
        stage.save(&format!("record-bar-{percent}-{}", page + 1));
    }
}

/// A frame around a region with its bar below, as on screen.
fn framed(stage: &mut Stage, region: Rect, phase: Phase) {
    let monitor = stage.monitor();
    const SIDES: [&str; 4] = ["top", "bottom", "left", "right"];
    for (edge, side) in place::edges(region, monitor, true).into_iter().zip(SIDES) {
        let Some(edge) = edge else {
            continue;
        };
        let window = themed!(stage, RecordEdgeWindow);
        window.set_paused(phase == Phase::Paused);
        window.set_side(side.into());
        stage.lay(&window, edge.rect);
    }
    let window = themed!(stage, RecordBarWindow);
    set_face(&window, &face(phase));
    settle(stage, &window);
    let size = natural!(stage, window);
    let (at, over) = place::bar(region, &[monitor], |_| size, true).expect("a place");
    assert!(!over && at.intersect(region).is_none());
    stage.lay(&window, at);
}

fn card(stage: &mut Stage, at: (i32, i32), warnings: Vec<&'static str>, error: &str) {
    let mut bgra = Vec::new();
    for i in 0..254u32 * 142 {
        let shade = if (i % 254 / 30 + i / 254 / 30) % 2 == 0 {
            220
        } else {
            190
        };
        bgra.extend([shade, shade - 20, shade - 40, 255]);
    }
    let clip = Clip {
        saved: Saved {
            path: PathBuf::from(r"C:\Users\x\Videos\TinyToys\Recording 2026-12-29 14-20-05.mp4"),
            bytes: 8_808_038,
            duration: Duration::from_secs(42),
            warnings,
        },
        place: Place {
            work: stage.monitor().work,
            dpi: stage.monitor().dpi,
        },
        picture: Picture::new(254, 142, bgra),
    };
    let window = themed!(stage, RecordCardWindow);
    fill(&window, &clip);
    window.set_error(error.into());
    settle(stage, &window);
    let size = stage.size_of(272.0, window.get_wanted_height());
    stage.lay(&window, rect(at.0, at.1, size.0, size.1));
}

fn record(dark: bool, scale: f32) {
    let percent = (scale * 100.0) as u32;
    let mut stage = Stage::new(dark, scale);
    setup_and_countdown(&mut stage);
    stage.save(&format!("record-setup-{percent}"));
    bar_states(&mut stage, percent);
    stage.clear();
    framed(&mut stage, rect(40, 40, 520, 300), Phase::Recording);
    framed(&mut stage, rect(680, 40, 520, 300), Phase::Paused);
    stage.save(&format!("record-frame-{percent}"));
    stage.clear();
    card(&mut stage, (20, 20), Vec::new(), "");
    card(
        &mut stage,
        (700, 20),
        vec![text::DROPPED, text::WASHED_OUT],
        "Clipboard is busy. Try again.",
    );
    stage.save(&format!("record-card-{percent}"));
}

#[test]
fn recording_light() {
    record(false, 1.0);
}

#[test]
fn recording_dark() {
    record(true, 1.0);
}

// A thread of its own per scale: the platform is set once.
#[test]
fn recording_light_at_150_percent() {
    record(false, 1.5);
}

#[test]
fn recording_dark_at_150_percent() {
    record(true, 1.5);
}

#[test]
fn a_warning_wins_over_a_tooltip_and_a_tooltip_over_the_stop_line() {
    let _stage = Stage::new(false, 1.0);
    let window = RecordBarWindow::new().expect("a window");
    set_face(&window, &face(Phase::Recording));
    assert_eq!(window.get_line(), "Stop  Win+Shift+E");
    window.set_tip("Pause".into());
    assert_eq!(window.get_line(), "Pause");
    window.set_hint(text::DROPPED.into());
    assert_eq!(window.get_line(), text::DROPPED);
}

#[test]
fn a_shown_window_is_gone_only_after_it_is_hidden() {
    let _stage = Stage::new(false, 1.0);
    let edge = RecordEdgeWindow::new().expect("a window");
    edge.show().expect("shown");
    let weak = edge.as_weak();
    drop(OnScreen(edge));
    assert!(weak.upgrade().is_none());
    // why the guard is needed: the handle alone takes nothing off the screen
    let bare = ScrollEdgeWindow::new().expect("a window");
    bare.show().expect("shown");
    let weak = bare.as_weak();
    drop(bare);
    let left = weak.upgrade().expect("still there");
    left.hide().expect("hidden");
}
