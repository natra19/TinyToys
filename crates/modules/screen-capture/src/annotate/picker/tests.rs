use std::sync::Arc;
use tt_core::capture::document::{Document, TextMask, TextRaster, Variant};
use tt_core::capture::{Picture, Point};

use super::*;
use crate::annotate::Prefs;

struct NoText;
impl TextRaster for NoText {
    fn rasterise(&mut self, _: &str, _: u32) -> Option<TextMask> {
        TextMask::new(1, 1, vec![0])
    }
}

fn editor(tool: Tool) -> Editor {
    let bytes = [30u8, 20, 10, 255].repeat(100 * 80);
    let base = Arc::new(Picture::new(100, 80, bytes).expect("picture"));
    let document = Document::new(100, 80, 100).expect("document");
    let prefs = Prefs {
        tool,
        ..Prefs::default()
    };
    Editor::over(base, document, Box::new(NoText), prefs)
}

#[test]
fn each_tool_keeps_its_own_style() {
    let mut editor = editor(Tool::Arrow);
    editor.command(Action::Pick(Pick::Choose(3)));
    editor.command(Action::Tool(Tool::Highlight));
    assert_eq!(editor.prefs().style.colour, Colour::Yellow);
    editor.command(Action::Tool(Tool::Arrow));
    assert_eq!(editor.prefs().style.variant, Variant::Curve);
}

#[test]
fn the_keys_move_and_take_a_style() {
    let mut editor = editor(Tool::Box);
    assert!(!editor.panel_key(Key::Down));
    editor.command(Action::Pick(Pick::Styles));
    assert!(editor.panel_key(Key::Right));
    assert!(editor.panel_key(Key::Down));
    assert!(editor.panel_key(Key::Enter));
    assert_eq!(editor.prefs().style.variant, options(Tool::Box)[4].0);
    assert!(!editor.panel_key(Key::Escape));
}

#[test]
fn a_typed_colour_applies_only_when_whole() {
    let mut editor = editor(Tool::Arrow);
    editor.command(Action::Pick(Pick::Custom));
    for c in "12AB".chars() {
        editor.panel_key(Key::Char(c));
    }
    editor.panel_key(Key::Enter);
    assert_eq!(editor.prefs().style.colour, Colour::Red);
    editor.panel_key(Key::Char('E'));
    editor.panel_key(Key::Char('F'));
    editor.panel_key(Key::Enter);
    let rgb = [0x12, 0xAB, 0xEF];
    assert_eq!(editor.prefs().style.colour, Colour::Custom(rgb));
    assert_eq!(editor.prefs().recent[0], Some(rgb));
}

#[test]
fn a_sampled_colour_under_a_hide_is_the_cover() {
    let mut editor = editor(Tool::Hide);
    editor.pressed(Point { x: 10, y: 10 });
    editor.released(Point { x: 60, y: 60 });
    editor.command(Action::Tool(Tool::Arrow));
    editor.command(Action::Pick(Pick::Sample));
    editor.pressed(Point { x: 30, y: 30 });
    assert_eq!(editor.prefs().style.colour, Colour::Custom([17, 20, 24]));
    assert!(!editor.panel_key(Key::Escape));
}
