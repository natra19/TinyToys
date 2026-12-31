//! The panel and the frame of a scrolling capture, in every state, beside a made-up page.

use tt_core::capture::scroll::{End, Event, ScrollStop};
use tt_core::capture::stitch::Refusal;

use super::*;
use crate::scroll::{Command, PanelMode, State, chip, edges, panel, set_face, tips};
use crate::ui::{ScrollChipWindow, ScrollEdgeWindow, ScrollPanelWindow, Tips};

const REGION: Rect = Rect {
    origin: Point { x: 60, y: 120 },
    width: 620,
    height: 560,
};

fn running(rows: u32) -> State {
    let mut state = State::new(REGION.height, false);
    state.report(progress(rows, false));
    state
}

fn progress(rows: u32, lost: bool) -> Event {
    Event::Progress {
        rows,
        max_rows: 30_000,
        lost: lost.then_some(Refusal::NoMatch),
        marks: 0,
        warnings: 0,
    }
}

fn states() -> Vec<(&'static str, State)> {
    let mut auto = running(2480);
    auto.command(Command::Scroll);
    let mut paused = running(2480);
    paused.command(Command::Scroll);
    paused.report(Event::Paused(true));
    let mut lost = running(2480);
    lost.report(progress(2480, true));
    let stopped_by = |reason| {
        let mut state = running(1310);
        state.command(Command::Scroll);
        state.report(Event::ScrollingStopped(reason));
        state
    };
    let elevated = State::new(REGION.height, true);
    let mut confirm = running(2480);
    confirm.command(Command::Cancel);
    let ended = |end| {
        let mut state = running(2480);
        state.ended(end, true);
        state
    };
    let mut finishing = running(2480);
    finishing.command(Command::Done);
    vec![
        ("manual", running(1310)),
        ("auto", auto),
        ("paused", paused),
        ("lost", lost),
        ("mouse-moved", stopped_by(ScrollStop::PointerMoved)),
        ("focus-lost", stopped_by(ScrollStop::FocusLost)),
        ("covered", stopped_by(ScrollStop::Covered)),
        ("input-failed", stopped_by(ScrollStop::InputFailed)),
        ("wheel-elsewhere", stopped_by(ScrollStop::WheelElsewhere)),
        ("no-movement", stopped_by(ScrollStop::NoMovement)),
        ("administrator", elevated),
        ("confirm", confirm),
        ("finishing", finishing),
        ("stopped-changed", ended(End::LostMatch)),
        ("stopped-closed", ended(End::TargetClosed)),
        ("stopped-display", ended(End::DisplayChanged)),
        ("stopped-source", ended(End::SourceFailed)),
        ("stopped-time", ended(End::TimeLimit)),
    ]
}

/// A page with rows of different shades, for the small picture.
fn small_page() -> slint::Image {
    let (width, height) = (112u32, 140u32);
    let bytes: Vec<u8> = (0..width * height)
        .flat_map(|i| {
            let (x, y) = (i % width, i / width);
            let ink = y % 12 < 4 && x > 8 && x < 40 + (y / 12 * 17) % 60;
            let shade = if ink { 90 } else { 244 };
            [shade, shade, shade, 255]
        })
        .collect();
    crate::output::resample::image(width, height, &bytes)
}

fn scene(stage: &mut Stage, state: &State, tip: bool) {
    let monitor = stage.monitor();
    for y in REGION.top()..REGION.bottom() {
        for x in REGION.left()..REGION.right() {
            let line = y % 28 < 9 && x > REGION.left() + 24 && x < REGION.right() - 80;
            let shade = if line { 120 } else { 250 };
            stage.canvas[(y as u32 * WIDTH + x as u32) as usize] =
                Rgb8Pixel::new(shade, shade, shade);
        }
    }
    let face = state.face();
    if let Some(lost) = face.frame {
        for at in edges(REGION, monitor, lost) {
            let edge = themed!(stage, ScrollEdgeWindow);
            edge.set_lost(lost);
            stage.lay(&edge, at);
        }
        let label = themed!(stage, ScrollChipWindow);
        label.set_text(if lost { "Match lost" } else { "620 \u{d7} 560" }.into());
        label.set_lost(lost);
        let size = natural!(stage, label);
        let at = chip(REGION, monitor, size).expect("room");
        stage.lay(&label, at);
    }
    let window = themed!(stage, ScrollPanelWindow);
    tips(&window);
    set_face(&window, &face);
    window.set_preview(small_page());
    if tip {
        window.global::<Tips<'_>>().invoke_show(
            "TinyToys checks every join, but a page with repeating or changing content can \
             still be joined wrongly. Look through long captures before you rely on them."
                .into(),
            0.0,
            0.0,
        );
    }
    let size = natural!(stage, window);
    // manual mode has the scroll button and the row under it, a stopped one three rows
    let rows = match face.mode {
        PanelMode::Manual | PanelMode::Auto => 2,
        PanelMode::Stopped => 3,
        PanelMode::Confirm => 1,
        PanelMode::Finishing => 0,
    };
    let bare = stage.size_of(232.0, 300.0).1;
    let most = stage.size_of(232.0, 560.0).1;
    assert!(
        size.1 >= bare + stage.size_of(0.0, 40.0).1 * rows && size.1 <= most,
        "{size:?}"
    );
    let (at, overlaps) = panel(REGION, &[monitor], |_| size).expect("a monitor");
    assert!(!overlaps);
    stage.lay(&window, at);
}

fn render(dark: bool, scale: f32) {
    let percent = (scale * 100.0) as u32;
    let mut stage = Stage::new(dark, scale);
    let blank = stage.canvas.clone();
    let mut all = states();
    all.push(("tooltip", running(1310)));
    for (name, state) in all {
        stage.canvas.clone_from(&blank);
        scene(&mut stage, &state, name == "tooltip");
        stage.save(&format!("scroll-{name}-{percent}"));
    }
}

#[test]
fn every_state_draws_in_light() {
    render(false, 1.0);
}

#[test]
fn every_state_draws_in_dark() {
    render(true, 1.0);
}

#[test]
fn every_state_draws_at_150_percent_in_light() {
    render(false, 1.5);
}

#[test]
fn every_state_draws_at_150_percent_in_dark() {
    render(true, 1.5);
}
