//! Pinned pictures.

use super::*;
use crate::pin::PinEvent;

/// A capture whose top left corner is hidden, over pixels that must not come back.
fn hidden_shot() -> Shot {
    let mut shot = shot(40, 30);
    let style = Style {
        colour: Colour::Red,
        width: Width::Medium,
        ..Style::default()
    };
    shot.document
        .add(
            Shape::Hide {
                area: Rect::from_edges(0, 0, 10, 10),
                style: HideStyle::Solid,
            },
            style,
        )
        .expect("added");
    shot
}

fn pinned_pixels(t: &Setup, at: usize) -> Vec<u8> {
    let pins = t.after.0.pins.borrow();
    pins[at].held.borrow().shot.base.bgra().to_vec()
}

#[test]
fn pinning_shows_no_card_and_writes_nothing() {
    let t = setup(|o| o.auto_save = true);
    t.finish(shot(40, 30), Finish::Pin);
    assert_eq!(t.after.pins().len(), 1);
    assert_eq!(t.headline(), None);
    assert!(t.files().is_empty());
    let (_, window) = t.after.pins().remove(0);
    assert_eq!(window.upgrade().expect("on screen").get_zoom_text(), "100%");
}

#[test]
fn a_hidden_area_is_not_in_the_pinned_pixels() {
    let t = setup(|_| {});
    t.finish(hidden_shot(), Finish::Pin);
    let pixels = pinned_pixels(&t, 0);
    assert_eq!(pixels[..4], [0x18, 0x14, 0x11, 255], "painted over");
    assert_eq!(pixels[pixels.len() - 4..], [200, 200, 200, 200]);
    // nothing is left to draw: what the pin copies is what it shows
    let pins = t.after.0.pins.borrow();
    let held = pins[0].held.borrow();
    assert!(held.shot.document.annotations().is_empty());
}

#[test]
fn the_card_pins_its_capture_and_goes() {
    let t = setup(|_| {});
    t.finish(shot(40, 30), Finish::Copy);
    t.card_event(CardEvent::Pin);
    assert_eq!(t.after.pins().len(), 1);
    assert_eq!(t.headline(), None);
}

#[test]
fn a_ninth_pin_is_refused_and_the_card_says_why() {
    let t = setup(|_| {});
    for _ in 0..8 {
        t.finish(shot(40, 30), Finish::Pin);
    }
    t.finish(shot(40, 30), Finish::Pin);
    assert_eq!(t.after.pins().len(), 8);
    assert_eq!(t.error(), "Close a pinned picture first.");
    let first = t.after.pins().remove(0).0;
    t.after.0.pin_event(first, PinEvent::Close);
    assert_eq!(t.after.pins().len(), 7);
    t.card_event(CardEvent::Pin);
    assert_eq!(t.after.pins().len(), 8);
}

#[test]
fn a_closed_pin_leaves_the_screen_and_so_do_all_of_them_with_the_module() {
    let t = setup(|_| {});
    t.finish(shot(40, 30), Finish::Pin);
    t.finish(shot(40, 30), Finish::Pin);
    let mut pins = t.after.pins().into_iter();
    let (first, closed) = pins.next().expect("one");
    let (_, other) = pins.next().expect("two");
    t.after.0.pin_event(first, PinEvent::Close);
    assert!(closed.upgrade().is_none(), "hidden, not only dropped");
    assert!(other.upgrade().is_some());
    drop(t.after);
    assert!(other.upgrade().is_none());
}

#[test]
fn a_pin_copies_and_saves_and_says_so() {
    let t = setup(|_| {});
    t.finish(hidden_shot(), Finish::Pin);
    let (id, window) = t.after.pins().remove(0);
    let status = || window.upgrade().expect("open").get_status().to_string();
    t.after.0.pin_event(id, PinEvent::Copy);
    worker::pump();
    assert_eq!(status(), "Copied");
    t.after.0.pin_event(id, PinEvent::Save);
    worker::pump();
    assert_eq!(status(), "Saved");
    let (_, _, rgba) = pixels(&t.folder.path().join("shots").join(&t.files()[0]));
    assert_eq!(rgba[..4], [0x11, 0x14, 0x18, 255]);
    assert_eq!(t.headline(), None, "a pin's outputs show no card");
}

#[test]
fn keys_of_a_pin_change_its_zoom_and_opacity_within_limits() {
    let t = setup(|_| {});
    t.finish(shot(400, 300), Finish::Pin);
    let (_, window) = t.after.pins().remove(0);
    let window = window.upgrade().expect("open");
    for _ in 0..20 {
        window.invoke_zoom_step(1);
    }
    assert_eq!(window.get_zoom_text(), "400%");
    for _ in 0..20 {
        window.invoke_zoom_step(-1);
    }
    assert_eq!(window.get_zoom_text(), "25%");
    for _ in 0..20 {
        window.invoke_fade_step(-1);
    }
    assert_eq!(window.get_opacity_text(), "Opacity 30%");
}

#[test]
fn the_preview_pins_what_it_shows() {
    let t = previewing();
    t.draw_box();
    t.preview_event(PreviewEvent::Pin);
    assert_eq!(t.after.pins().len(), 1);
    let red = |pixels: &[u8]| pixels.chunks(4).any(|p| p[..3] == [0x4B, 0x29, 0xFF]);
    assert!(red(&pinned_pixels(&t, 0)), "the box is part of it");
    t.preview(|preview| {
        assert_eq!(preview.window().get_status(), "Pinned to the screen");
    });
}

#[test]
fn a_long_pin_stops_zooming_before_the_window_gets_too_large() {
    let t = setup(|_| {});
    t.finish(shot(600, 9_000), Finish::Pin);
    let (_, window) = t.after.pins().remove(0);
    let window = window.upgrade().expect("open");
    for _ in 0..20 {
        window.invoke_zoom_step(1);
        worker::pump();
    }
    // 200 % would be 18,000 px long
    assert_eq!(window.get_zoom_text(), "150%");
    assert!(window.get_wanted_height() <= 16_388.0);
}

#[test]
fn a_reduced_pin_gets_its_picture_from_a_worker() {
    let t = setup(|_| {});
    t.finish(shot(400, 300), Finish::Pin);
    let (_, window) = t.after.pins().remove(0);
    let window = window.upgrade().expect("open");
    let width = || window.get_picture().size().width;
    assert_eq!(width(), 400);
    // the next step is asked for before the first picture came
    window.invoke_zoom_step(-1);
    window.invoke_zoom_step(-1);
    assert_eq!(width(), 400, "stretched until then");
    worker::pump();
    assert_eq!(window.get_zoom_text(), "67%");
    assert_eq!(width(), 268, "the newest zoom wins");
}

#[test]
fn the_wheel_zooms_and_a_new_scale_lays_the_pin_out_again() {
    use slint::ComponentHandle;
    let t = setup(|_| {});
    t.finish(shot(600, 400), Finish::Pin);
    let (_, window) = t.after.pins().remove(0);
    let window = window.upgrade().expect("open");
    // where the window goes is not seen headless: `pin::state` tests that
    window.invoke_zoom_at(-1, 602.0, 402.0);
    assert_eq!(window.get_zoom_text(), "75%");

    window
        .window()
        .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: 2.0 });
    t.after.0.pins.borrow()[0].pin.rescale();
    // one picture pixel for a screen pixel, at any scale
    assert_eq!(window.get_picture_width(), 225.0);
}

#[test]
fn a_pin_that_cannot_be_made_is_said_on_the_card() {
    let t = setup(|_| {});
    t.finish(shot(40, 30), Finish::Copy);
    let held = t.after.0.last.borrow().clone().expect("a capture");
    t.after.0.pinned(&held, extras::Asked::Card, false);
    assert_eq!(t.error(), "Couldn\u{2019}t pin the picture.");
}

#[test]
fn the_preview_says_pinned_only_when_the_pin_is_there() {
    let t = previewing();
    t.draw_box();
    t.after.0.preview_event(PreviewEvent::Pin);
    t.preview(|preview| assert_eq!(preview.window().get_status(), ""));
    worker::pump();
    t.preview(|preview| assert_eq!(preview.window().get_status(), "Pinned to the screen"));
}
