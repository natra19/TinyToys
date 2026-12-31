//! Hostile text through the real layout and renderer, into a buffer instead of a screen.

use std::rc::Rc;
use std::time::Instant;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter};
use slint::{ComponentHandle, PhysicalSize, Rgb8Pixel};

use super::{LIGHT, guard, settle, view};
use crate::windows::NoteWindow;
use crate::windows::ui::NoteState;

struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

fn draw(screen: &MinimalSoftwareWindow, width: u32, height: u32) {
    let mut buffer = vec![Rgb8Pixel::default(); (width * height) as usize];
    screen.request_redraw();
    screen.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, width as usize);
    });
}

/// Opens the text for reading, rolled up and in the editor, and draws each at the least and at
/// an ordinary size.
fn show(name: &str, text: &str, text_size: u8) {
    let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    // fails when this thread has a platform already, from an earlier case
    let _ = slint::platform::set_platform(Box::new(Headless(screen.clone())));
    let started = Instant::now();
    let mut start = view(text);
    start.text_size = text_size;
    let note = NoteWindow::open(start, &LIGHT, guard(), |_| {}).expect("a note window");
    let ui = &note.inner.ui;
    for (width, height) in [(180, 120), (280, 240)] {
        screen.set_size(PhysicalSize::new(width, height));
        for state in ["reading", "rolled", "editing"] {
            ui.set_rolled(state == "rolled");
            if state == "editing" {
                note.inner.start_editing(None);
                assert_eq!(ui.get_state(), NoteState::Editing);
            }
            let at = Instant::now();
            settle();
            draw(&screen, width, height);
            println!("{name}, {state} {width}: {:?}", at.elapsed());
        }
        note.inner.stop_editing();
    }
    ui.window().hide().expect("hidden");
    println!("{name}: {:?} in all", started.elapsed());
}

macro_rules! hostile {
    ($name:ident, $text:expr) => {
        #[test]
        fn $name() {
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::ZERO);
            show(stringify!($name), &$text, 24);
        }
    };
}

hostile!(many_marks_on_one_line, "*a* ".repeat(70_000));
hostile!(links_on_one_line, "[a](https://a.b) ".repeat(20_000));
hostile!(one_line_of_a_megabyte, "a".repeat(1 << 20));
hostile!(one_line_of_words, "word ".repeat(200_000));
hostile!(half_a_million_lines, "a\n".repeat(500_000));
hostile!(a_long_heading, format!("# {}", "a ".repeat(400_000)));
hostile!(a_long_check, format!("- [ ] {}", "*a* ".repeat(100_000)));
hostile!(
    nested_marks,
    format!("{}a{}", "**_~~".repeat(40_000), "~~_**".repeat(40_000))
);
hostile!(combining_marks, format!("a{}", "\u{301}".repeat(200_000)));
hostile!(wide_ligatures, "\u{FDFD}".repeat(100_000));
hostile!(tabs, "\t".repeat(200_000));
hostile!(right_to_left, "\u{5d0}\u{202e}a\u{200f} ".repeat(50_000));
hostile!(line_separators, "a\u{2028}".repeat(100_000));
hostile!(control_characters, "a\u{0}\u{1}\u{b}\u{c}\r".repeat(50_000));
