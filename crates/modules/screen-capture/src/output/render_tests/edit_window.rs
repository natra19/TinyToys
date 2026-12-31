//! The edit window driven by real pointer and key events, and pictures of its new states.

use std::cell::RefCell;
use std::rc::Rc;

use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{LogicalPosition, SharedString};
use tt_core::capture::document::Shape;

use super::*;
use crate::preview::PreviewEvent;

struct Window {
    screen: Rc<MinimalSoftwareWindow>,
    preview: Preview,
    events: Rc<RefCell<Vec<PreviewEvent>>>,
    size: (u32, u32),
}

fn open(picture: Picture, long: bool, dark: bool, size: (u32, u32)) -> Window {
    let screen = screen();
    let mut shot = shot(picture);
    shot.long = long;
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&events);
    let preview = Preview::new(shot, &theme(dark), Prefs::default(), move |event| {
        sink.borrow_mut().push(event);
    })
    .expect("a window");
    preview.window().show().expect("shown");
    preview.window().invoke_grab_focus();
    screen.dispatch_event(WindowEvent::WindowActiveChanged(true));
    let window = Window {
        screen,
        preview,
        events,
        size,
    };
    window.draw(1.0);
    window.preview.refresh();
    window.draw(1.0);
    window
}

impl Window {
    fn draw(&self, scale: f32) -> Vec<Rgb8Pixel> {
        let px = |side: u32| (side as f32 * scale).round() as u32;
        draw(&self.screen, scale, px(self.size.0), px(self.size.1))
    }

    fn save(&self, name: &str, dark: bool, scale: f32) {
        let drawn = self.draw(scale);
        let shade = if dark { "dark" } else { "light" };
        let px = |side: u32| (side as f32 * scale).round() as u32;
        save(
            &format!("edit-{name}-{shade}"),
            &drawn,
            px(self.size.0),
            px(self.size.1),
        );
    }

    fn send(&self, event: WindowEvent) {
        self.screen.dispatch_event(event);
        slint::platform::update_timers_and_animations();
    }

    fn down(&self, text: impl Into<SharedString>) {
        self.send(WindowEvent::KeyPressed { text: text.into() });
    }

    fn up(&self, text: impl Into<SharedString>) {
        self.send(WindowEvent::KeyReleased { text: text.into() });
    }

    fn tap(&self, text: impl Into<SharedString> + Clone) {
        self.down(text.clone());
        self.up(text);
    }

    fn pointer_down(&self, at: (f32, f32), button: PointerEventButton) {
        let position = LogicalPosition::new(at.0, at.1);
        self.send(WindowEvent::PointerMoved { position });
        self.send(WindowEvent::PointerPressed { position, button });
    }

    fn pointer_to(&self, at: (f32, f32)) {
        let position = LogicalPosition::new(at.0, at.1);
        self.send(WindowEvent::PointerMoved { position });
    }

    fn pointer_up(&self, at: (f32, f32), button: PointerEventButton) {
        let position = LogicalPosition::new(at.0, at.1);
        self.send(WindowEvent::PointerReleased { position, button });
    }

    fn drag_with(&self, button: PointerEventButton, from: (f32, f32), to: (f32, f32)) {
        self.pointer_down(from, button);
        self.pointer_to(to);
        self.pointer_up(to, button);
    }

    fn drag(&self, from: (f32, f32), to: (f32, f32)) {
        self.drag_with(PointerEventButton::Left, from, to);
    }

    fn wheel(&self, at: (f32, f32), delta_y: f32) {
        let position = LogicalPosition::new(at.0, at.1);
        self.send(WindowEvent::PointerMoved { position });
        self.send(WindowEvent::PointerScrolled {
            position,
            delta_x: 0.0,
            delta_y,
        });
    }

    fn tool(&self) -> String {
        self.preview.window().get_bar().tool.to_string()
    }

    fn hand(&self) -> bool {
        self.preview.window().get_hand_active()
    }

    fn shapes(&self) -> usize {
        self.preview.document().annotations().len()
    }

    fn scroll(&self) -> (u32, u32) {
        self.preview.view().scroll
    }
}

#[test]
fn it_opens_ready_to_draw_and_the_first_drag_draws() {
    let w = open(page(720, 420), false, false, (900, 650));
    assert_eq!(w.tool(), "arrow");
    assert!(!w.hand());
    w.drag((100.0, 100.0), (250.0, 200.0));
    assert_eq!(w.shapes(), 1);
    assert!(w.preview.is_unsaved());
}

#[test]
fn a_long_capture_opens_with_the_hand() {
    let w = open(page(1210, 30_000), true, false, (900, 650));
    assert_eq!(w.tool(), "hand");
    w.drag((200.0, 400.0), (200.0, 100.0));
    assert_eq!(w.scroll().1, 300);
    assert_eq!(w.shapes(), 0);
    // nothing pans beyond the top
    w.drag((200.0, 50.0), (200.0, 500.0));
    assert_eq!(w.scroll().1, 0);
}

#[test]
fn space_is_the_hand_while_it_is_held() {
    let w = open(page(720, 3000), false, false, (900, 650));
    w.down(" ");
    assert!(w.hand());
    w.drag((200.0, 400.0), (200.0, 250.0));
    assert_eq!((w.scroll().1, w.shapes()), (150, 0));
    w.up(" ");
    assert!(!w.hand());
    assert_eq!(w.tool(), "arrow");
    w.drag((100.0, 100.0), (250.0, 200.0));
    assert_eq!(w.shapes(), 1);
}

#[test]
fn the_middle_button_pans_with_any_tool() {
    let w = open(page(720, 3000), false, false, (900, 650));
    w.drag_with(PointerEventButton::Middle, (200.0, 400.0), (200.0, 300.0));
    assert_eq!((w.scroll().1, w.shapes()), (100, 0));
    assert_eq!(w.tool(), "arrow");
}

#[test]
fn losing_the_window_lets_go_of_the_hand() {
    let w = open(page(720, 420), false, false, (900, 650));
    w.down(" ");
    assert!(w.hand());
    w.send(WindowEvent::WindowActiveChanged(false));
    w.draw(1.0);
    assert!(!w.hand(), "the release never comes");
}

#[test]
fn space_presses_no_focused_button() {
    let w = open(page(720, 420), false, false, (900, 650));
    for _ in 0..30 {
        w.tap(Key::Tab);
        w.tap(" ");
        w.draw(1.0);
    }
    assert!(w.events.borrow().is_empty(), "{:?}", w.events.borrow());
    assert_eq!(w.tool(), "arrow");
    assert!(!w.preview.window().get_cropping() && !w.preview.window().get_resizing());
}

#[test]
fn space_is_typed_in_a_text_and_in_a_resize_field() {
    let w = open(page(720, 420), false, false, (900, 650));
    w.tap("t");
    w.drag((100.0, 150.0), (100.0, 150.0));
    w.draw(1.0);
    for key in ["a", " ", "b"] {
        w.tap(key);
    }
    assert!(!w.hand());
    let document = w.preview.document();
    let texts: Vec<_> = document
        .annotations()
        .iter()
        .filter_map(|a| match &a.shape {
            Shape::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(texts, ["a b"]);
    w.draw(1.0);

    w.tap("s");
    w.draw(1.0);
    assert!(w.preview.window().get_resizing());
    w.tap(" ");
    assert!(!w.hand());
    assert!(w.preview.window().get_resize_width().contains(' '));
    w.tap(Key::Escape);
    w.draw(1.0);
    assert!(!w.preview.window().get_resizing());
    w.down(" ");
    assert!(w.hand(), "the hand again once the panel is gone");
}

#[test]
fn typing_a_width_and_enter_resize_the_picture() {
    let w = open(page(720, 420), false, false, (900, 650));
    w.tap("s");
    w.draw(1.0);
    // the field opens with its text selected
    for key in ["3", "6", "0"] {
        w.tap(key);
    }
    assert_eq!(w.preview.window().get_resize_height(), "210");
    assert_eq!(
        w.preview.window().get_resize_result(),
        "Result: 360 \u{d7} 210 px"
    );
    w.tap(Key::Return);
    w.draw(1.0);
    assert!(!w.preview.window().get_resizing());
    assert_eq!(w.preview.document().output_size(), (360, 210));
    assert_eq!(w.preview.window().get_size_text(), "360 \u{d7} 210");
}

#[test]
fn the_wheel_scrolls_zooms_and_turns_sideways() {
    let w = open(page(1210, 6000), false, false, (900, 650));
    w.wheel((200.0, 300.0), -120.0);
    assert!(w.scroll().1 > 0);
    let fitted = w.preview.view().zoom;
    w.down(Key::Control);
    w.wheel((200.0, 300.0), 120.0);
    w.up(Key::Control);
    assert!(w.preview.view().zoom > fitted);
    for _ in 0..6 {
        w.preview.window().invoke_zoom_step(1);
    }
    let before = w.scroll();
    w.down(Key::Shift);
    w.wheel((200.0, 300.0), -120.0);
    w.up(Key::Shift);
    assert!(w.scroll().0 > before.0, "{before:?} {:?}", w.scroll());
    assert_eq!(w.scroll().1, before.1);
}

#[test]
fn esc_on_a_fresh_window_closes_it() {
    let w = open(page(720, 420), false, false, (900, 650));
    w.tap(Key::Escape);
    assert_eq!(*w.events.borrow(), [PreviewEvent::Close]);
}

fn pictures(dark: bool) {
    let w = open(page(720, 420), false, dark, (900, 650));
    w.save("opened", dark, 1.0);
    w.save("opened-125", dark, 1.25);
}

fn resize_panel(dark: bool) {
    let w = open(page(720, 420), false, dark, (900, 650));
    w.tap("s");
    w.draw(1.0);
    w.preview.window().invoke_resize_percent(50);
    w.save("resize", dark, 1.0);
    w.preview.window().invoke_resize_typed(0, "90000".into());
    w.save("resize-too-large", dark, 1.0);
}

fn hand_zoomed(dark: bool) {
    let w = open(page(1210, 6000), false, dark, (900, 650));
    for _ in 0..5 {
        w.preview.window().invoke_zoom_step(1);
    }
    w.down(" ");
    w.pointer_to((250.0, 250.0));
    w.save("hand", dark, 1.0);
    w.pointer_down((250.0, 250.0), PointerEventButton::Left);
    w.pointer_to((200.0, 180.0));
    w.save("hand-dragging", dark, 1.0);
}

fn narrow(dark: bool) {
    let w = open(page(1210, 6000), true, dark, (800, 480));
    w.save("minimum", dark, 1.0);
    w.preview.window().invoke_act("tool-hide".into());
    w.save("minimum-hide", dark, 1.0);
    w.tap("s");
    w.save("minimum-resize", dark, 1.0);
}

macro_rules! shots {
    ($($test:ident: $call:expr;)*) => {$(
        #[test]
        fn $test() {
            $call;
        }
    )*};
}

shots! {
    shot_opened_light: pictures(false);
    shot_opened_dark: pictures(true);
    shot_resize_light: resize_panel(false);
    shot_resize_dark: resize_panel(true);
    shot_hand_light: hand_zoomed(false);
    shot_hand_dark: hand_zoomed(true);
    shot_minimum_light: narrow(false);
    shot_minimum_dark: narrow(true);
}
