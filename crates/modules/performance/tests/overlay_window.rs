//! The real overlay window on a hidden desktop of its own: nothing is shown to the user.
//!
//! `cargo test -p performance --test overlay_window`

use std::cell::RefCell;
use std::future::poll_fn;
use std::rc::Rc;
use std::task::{Poll, Waker};
use std::time::Duration;

use performance::overlay::{
    Metric, OverlayEvent, OverlayReport, OverlayWindow, State, Value, compose, native_overlay,
};
use tt_core::settings::{Overlay, OverlayLayout, OverlaySize};
use tt_win::overlay_window::live_hooks;
use tt_win::test_support::{
    ProbeWindow, active_window, desktop_name, layered_alpha, on_hidden_desktop, send_dpi_change,
    window_at, window_exists, window_styles, window_titled,
};
use tt_win::window_style::{Point, Rect, window_rect};

const TITLE: &str = "TinyToys overlay";

async fn sleep(millis: u64) {
    let state: Rc<RefCell<(bool, Option<Waker>)>> = Rc::default();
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

fn content(layout: OverlayLayout, size: OverlaySize) -> performance::overlay::Content {
    let settings = Overlay {
        layout,
        size,
        ..Overlay::default()
    };
    let value = |label, text: &str| {
        State::Value(Value {
            label,
            text: text.to_owned(),
        })
    };
    compose(
        &settings,
        &[
            (Metric::Cpu, value("CPU", "34%")),
            (Metric::Ram, value("RAM", "9.2 GB")),
        ],
    )
}

fn assert_overlay(window: isize, alpha: u8) {
    let styles = window_styles(window);
    assert!(
        styles.transparent
            && styles.layered
            && styles.no_activate
            && styles.tool
            && styles.topmost
            && !styles.app,
        "{styles:?}"
    );
    assert_eq!(layered_alpha(window), Some(alpha));
}

fn centre(rect: Rect) -> Point {
    Point {
        x: rect.x + rect.width / 2,
        y: rect.y + rect.height / 2,
    }
}

fn last_size(events: &RefCell<Vec<OverlayEvent>>) -> Option<(i32, i32)> {
    events.borrow().iter().rev().find_map(|event| match event {
        OverlayEvent::Sized(size) => Some(*size),
        _ => None,
    })
}

/// The window's size, which must be what was last said about it.
fn size_of(window: isize, said: (i32, i32)) -> Rect {
    let rect = window_rect(window).expect("rect");
    assert_eq!((rect.width, rect.height), said);
    rect
}

async fn scenario() {
    let under = ProbeWindow::open(Rect {
        x: 0,
        y: 0,
        width: 800,
        height: 600,
    })
    .expect("window below");
    let events: Rc<RefCell<Vec<OverlayEvent>>> = Rc::default();
    let log = events.clone();
    let report: OverlayReport = Rc::new(move |event| log.borrow_mut().push(event));
    let mut overlay: Box<dyn OverlayWindow> = native_overlay()(report).expect("overlay");
    assert!(window_titled(TITLE).is_none(), "made only when shown");
    assert!(!overlay.screens().is_empty());
    let active = active_window();

    let compact = content(OverlayLayout::Compact, OverlaySize::Medium);
    overlay.show(&compact).expect("show");
    overlay.set_opacity(85).expect("opacity");
    let at = Point { x: 12, y: 12 };
    overlay.place(at).expect("place");
    sleep(400).await;

    let window = window_titled(TITLE).expect("the window");
    assert_overlay(window, 217);
    let rect = size_of(window, last_size(&events).expect("its size"));
    assert_eq!((rect.x, rect.y), (at.x, at.y));
    assert!(rect.height >= 20 && rect.height <= 60 && rect.width > rect.height);
    assert_eq!(
        window_at(centre(rect)),
        under.id(),
        "a click must go through"
    );
    assert_eq!(active_window(), active, "showing must not activate");
    assert!(
        events
            .borrow()
            .iter()
            .any(|e| matches!(e, OverlayEvent::Foreground(_)))
    );

    // another size, then another opacity
    let expanded = content(OverlayLayout::Expanded, OverlaySize::Large);
    let said = overlay.show(&expanded).expect("show");
    sleep(200).await;
    let bigger = size_of(window, last_size(&events).unwrap_or(said));
    assert!(bigger.height > rect.height, "{bigger:?} after {rect:?}");
    // back to smaller content, the window shrinks to exactly what it was
    let said = overlay.show(&compact).expect("show");
    sleep(300).await;
    let small = size_of(window, last_size(&events).unwrap_or(said));
    assert_eq!((small.width, small.height), (rect.width, rect.height));
    overlay.show(&expanded).expect("show");
    sleep(300).await;
    overlay.set_opacity(70).expect("opacity");
    assert_overlay(window, 179);

    // what moves to monitors of other DPI send
    let logical = (
        bigger.width as f32 / dpi_scale(window),
        bigger.height as f32 / dpi_scale(window),
    );
    for dpi in [96u32, 120, 144, 192] {
        events.borrow_mut().clear();
        send_dpi_change(window, dpi, logical);
        sleep(300).await;
        let scale = dpi as f32 / 96.0;
        let now = window_rect(window).expect("rect");
        assert!(
            (now.width as f32 - logical.0 * scale).abs() <= 2.0
                && (now.height as f32 - logical.1 * scale).abs() <= 2.0,
            "{dpi}: {now:?} for {logical:?}"
        );
        if let Some(said) = last_size(&events) {
            assert_eq!(said, (now.width, now.height), "{dpi}");
        }
        let corner = Point { x: 300, y: 200 };
        overlay.place(corner).expect("place");
        let placed = window_rect(window).expect("rect");
        assert_eq!((placed.x, placed.y), (corner.x, corner.y), "{dpi}");
        assert_overlay(window, 179);
    }

    // hidden means destroyed; shown again it is an overlay again
    overlay.hide();
    sleep(200).await;
    assert!(!window_exists(window));
    overlay.show(&compact).expect("show again");
    overlay.place(at).expect("place");
    sleep(400).await;
    let again = window_titled(TITLE).expect("a new window");
    assert_overlay(again, 179);
    assert_eq!(
        window_at(centre(window_rect(again).expect("rect"))),
        under.id()
    );
    assert_eq!(active_window(), active);

    // hidden before its native window exists
    overlay.hide();
    overlay.show(&compact).expect("show");
    overlay.hide();
    sleep(300).await;
    assert!(window_titled(TITLE).is_none());

    events.borrow_mut().clear();
    drop(overlay);
    sleep(300).await;
    assert!(window_titled(TITLE).is_none());
    assert_eq!(live_hooks(), 0);
    assert!(events.borrow().is_empty(), "no report after drop");
}

fn dpi_scale(window: isize) -> f32 {
    tt_win::test_support::window_dpi(window) as f32 / 96.0
}

fn run() {
    let desktop = desktop_name().expect("desktop");
    assert!(desktop.starts_with("tt-hidden-"), "not on a hidden desktop");
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .with_winit_window_attributes_hook(|attributes| match tt_ui::creating_tool_window() {
            // as the app does
            Some(tt_ui::ToolWindow::Inactive) => attributes.with_active(false),
            _ => attributes,
        })
        .select()
        .expect("backend");
    let finished: Rc<RefCell<bool>> = Rc::default();
    let done = finished.clone();
    slint::spawn_local(async move {
        scenario().await;
        *done.borrow_mut() = true;
        slint::quit_event_loop().expect("quit");
    })
    .expect("spawn");
    slint::run_event_loop_until_quit().expect("event loop");
    assert!(*finished.borrow(), "the scenario did not finish");
}

fn main() {
    if on_hidden_desktop("overlay_window") {
        run();
        println!("overlay_window: ok");
    }
}
