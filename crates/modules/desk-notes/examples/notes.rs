//! One note with made-up content and the All notes window.
//!
//! `cargo run -p desk-notes --example notes -- [dark]`. Events are printed by name, never with
//! their text. Closing the note ends.

use std::cell::RefCell;
use std::rc::Rc;

use desk_notes::windows::{AllNotesWindow, Guard, ListEvent, NoteEvent, NoteView, NoteWindow};
use slint::winit_030::winit::platform::windows::WindowAttributesExtWindows;
use slint::winit_030::winit::window::WindowAttributes;
use tt_core::notes::NoteColor;
use tt_core::notes::place::Rect;
use tt_core::{Appearance, Rgb};
use tt_ui::{ToolWindow, creating_tool_window};

const TEXT: &str = "# Đi chợ\n- [ ] sữa tươi\n- [x] trứng\n- rau **muống**\n\n\
Xem [công thức](https://example.com) và `nước mắm`.";

/// What the app's window hook does for tool windows.
fn attributes(attributes: WindowAttributes) -> WindowAttributes {
    match creating_tool_window() {
        Some(ToolWindow::Active) => attributes.with_skip_taskbar(true),
        Some(ToolWindow::Inactive) => attributes.with_skip_taskbar(true).with_active(false),
        None => attributes,
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    slint::BackendSelector::new()
        .with_winit_window_attributes_hook(attributes)
        .select()?;
    let dark = std::env::args().any(|argument| argument == "dark");
    let appearance = Appearance {
        dark,
        accent: Rgb(0, 0x5f, 0xb8),
        high_contrast: None,
    };
    let guard: Guard = Rc::new(|run| run());
    let note: Rc<RefCell<Option<NoteWindow>>> = Rc::default();
    let list: Rc<RefCell<Option<AllNotesWindow>>> = Rc::default();
    let view = NoteView {
        text: TEXT.into(),
        color: NoteColor::Straw,
        text_size: 14,
        pinned: false,
        rolled: false,
        rect: Rect {
            x: 200,
            y: 200,
            width: 350,
            height: 300,
        },
        editing: false,
        activate: true,
        not_saved: false,
    };
    let (held, lists, looks) = (note.clone(), list.clone(), appearance);
    let opened = NoteWindow::open(view, &appearance, guard.clone(), move |event| match event {
        NoteEvent::Close | NoteEvent::Delete => {
            held.borrow_mut().take();
            let _ = slint::quit_event_loop();
        }
        NoteEvent::AllNotes => {
            let closing = lists.clone();
            let opened = AllNotesWindow::open(&looks, guard.clone(), move |event| {
                println!("{event:?}");
                if event == ListEvent::Closed {
                    closing.borrow_mut().take();
                }
            });
            *lists.borrow_mut() = opened.ok();
        }
        NoteEvent::TextChanged(text) => println!("text changed, {} bytes", text.len()),
        NoteEvent::Editing(on) => println!("editing {on}"),
        NoteEvent::Moved(rect) => println!("moved to {rect:?}"),
        _ => println!("another event"),
    })?;
    *note.borrow_mut() = Some(opened);
    slint::run_event_loop_until_quit()?;
    Ok(())
}
