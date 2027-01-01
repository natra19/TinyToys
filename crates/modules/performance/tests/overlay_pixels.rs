//! Whether Windows composites the overlay as drawn: our own overlay over our own red and blue
//! window on the real desktop, reading back only those pixels. It shows both for a few
//! seconds, so it runs only when asked for:
//!
//! `cargo test -p performance --test overlay_pixels -- --ignored --nocapture`

use std::cell::Cell;
use std::future::poll_fn;
use std::rc::Rc;
use std::task::{Poll, Waker};
use std::time::Duration;

use performance::overlay::{
    Metric, OverlayReport, OverlayWindow, State, Value, compose, native_overlay,
};
use tt_core::settings::{Overlay, OverlayBackground, OverlaySize};
use tt_win::test_support::{PatternWindow, screen_row, window_titled};
use tt_win::window_style::{Point, Rect, window_rect};

type Rgb = (u8, u8, u8);

async fn sleep(millis: u64) {
    let state: Rc<std::cell::RefCell<(bool, Option<Waker>)>> = Rc::default();
    let fired = state.clone();
    slint::Timer::single_shot(Duration::from_millis(millis), move || {
        let mut fired = fired.borrow_mut();
        fired.0 = true;
        if let Some(waker) = fired.1.take() {
            waker.wake();
        }
    });
    poll_fn(move |context| {
        let mut state = state.borrow_mut();
        if state.0 {
            return Poll::Ready(());
        }
        state.1 = Some(context.waker().clone());
        Poll::Pending
    })
    .await;
}

fn content(background: OverlayBackground) -> performance::overlay::Content {
    let settings = Overlay {
        background,
        size: OverlaySize::Large,
        ..Overlay::default()
    };
    let value = |label, text: &str| State::Value(Value::plain(label, text.to_owned()));
    compose(
        &settings,
        &[
            (Metric::Cpu, value("CPU", "34%")),
            (Metric::Ram, value("RAM", "9.2 GB")),
        ],
    )
}

/// The left end of the ground between the top edge and the text, and how many pixels of the
/// text's middle row are white.
fn read(window: isize) -> (Rect, Rgb, Rgb, usize) {
    let rect = window_rect(window).expect("rect");
    let inner = |y| screen_row(rect.x + 8, y, rect.width - 16).expect("pixels");
    let ground = inner(rect.y + 2);
    let white = (rect.height / 3..rect.height * 2 / 3)
        .step_by(2)
        .map(|y| {
            inner(rect.y + y)
                .iter()
                .filter(|p| p.0 > 0xF8 && p.1 > 0xF8 && p.2 > 0xF8)
                .count()
        })
        .sum();
    let first = ground.first().copied().unwrap_or_default();
    let last = ground.last().copied().unwrap_or_default();
    (rect, first, last, white)
}

async fn scenario() {
    let report: OverlayReport = Rc::new(|_| {});
    let mut overlay: Box<dyn OverlayWindow> = native_overlay()(report).expect("overlay");
    let at = Point { x: 120, y: 120 };
    let mut pattern = None;
    for background in [
        OverlayBackground::Panel,
        OverlayBackground::Faint,
        OverlayBackground::None,
        OverlayBackground::Panel,
    ] {
        overlay.show(&content(background)).expect("show");
        overlay.set_opacity(85).expect("opacity");
        overlay.place(at).expect("place");
        sleep(700).await;
        let window = window_titled("TinyToys overlay").expect("the overlay");
        if pattern.is_none() {
            let rect = window_rect(window).expect("rect");
            let area = Rect {
                x: rect.x - 20,
                y: rect.y - 20,
                width: rect.width + 40,
                height: rect.height + 40,
            };
            pattern = Some(PatternWindow::open_behind(window, area).expect("pattern"));
            sleep(700).await;
        }
        let (rect, left, right, white) = read(window);
        println!(
            "{background:?}: {} x {}, ground over red {left:?}, over blue {right:?}, \
             white text pixels {white}",
            rect.width, rect.height
        );
    }
    println!(
        "expected: Panel dark with a little of red and blue; Faint about two thirds of red and \
         blue; None pure red and blue; white text pixels well above 0 for Faint and None"
    );
    drop(pattern);
    drop(overlay);
}

fn main() {
    if !std::env::args().any(|argument| argument == "--ignored") {
        println!("overlay_pixels: ignored (shows windows on the desktop)");
        return;
    }
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .with_winit_window_attributes_hook(|attributes| match tt_ui::creating_tool_window() {
            // as the app does
            Some(tt_ui::ToolWindow::Inactive) => attributes.with_active(false),
            _ => attributes,
        })
        .select()
        .expect("backend");
    let finished: Rc<Cell<bool>> = Rc::default();
    let done = finished.clone();
    slint::spawn_local(async move {
        scenario().await;
        done.set(true);
        slint::quit_event_loop().expect("quit");
    })
    .expect("spawn");
    slint::run_event_loop_until_quit().expect("event loop");
    assert!(finished.get(), "the scenario did not finish");
}
