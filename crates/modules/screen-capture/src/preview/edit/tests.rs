use tt_core::capture::Picture;
use tt_core::capture::document::{Document, HideStyle, Shape};
use tt_core::capture::names::Stamp;
use tt_win::text_raster::GdiText;

use super::super::paint::Tiles;
use super::*;
use crate::preview::resize::Side;
use crate::render::TextCache;
use crate::shot::{Place, Shot};

const WIDTH: u32 = 1920;
const HEIGHT: u32 = 30_000;

fn canvas(width: u32, height: u32) -> Canvas {
    let mut canvas = Canvas::new(shot(width, height), Prefs::default());
    canvas.view.padding = 12;
    canvas.view.resize((600, 500));
    canvas
}

fn shot(width: u32, height: u32) -> Shot {
    let picture = Picture::new(
        width,
        height,
        vec![200; width as usize * height as usize * 4],
    )
    .expect("size matches");
    let place = Place {
        work: Rect::default(),
        dpi: 96,
    };
    let stamp = Stamp {
        year: 2026,
        month: 12,
        day: 29,
        hour: 14,
        minute: 20,
        second: 5,
    };
    Shot::new(picture, stamp, place).expect("a picture")
}

fn paint(canvas: &mut Canvas) -> Vec<u8> {
    canvas.follow();
    let view = canvas.view;
    let (scene, text) = canvas.editor.scene();
    canvas.tiles.paint(scene, &view, text).expect("painted")
}

/// The same view painted with nothing kept.
fn painted_anew(canvas: &mut Canvas) -> Vec<u8> {
    let view = canvas.view;
    let (scene, _) = canvas.editor.scene();
    let mut text = TextCache::new(Box::new(GdiText));
    Tiles::default()
        .paint(scene, &view, &mut text)
        .expect("painted")
}

fn drag(canvas: &mut Canvas, from: (f64, f64), to: (f64, f64)) {
    canvas.pointer(Pointer::Down, from.0, from.1, 1.0);
    canvas.pointer(Pointer::Move, to.0, to.1, 1.0);
    canvas.pointer(Pointer::Up, to.0, to.1, 1.0);
}

fn press(canvas: &mut Canvas, key: Key) -> Asked {
    canvas.key(key, false, false, 1.0)
}

fn tool(canvas: &mut Canvas, tool: Tool) {
    canvas.act(Action::Tool(tool));
}

#[test]
fn the_pointer_goes_through_zoom_and_scroll() {
    let mut c = canvas(WIDTH, HEIGHT);
    c.view.set_zoom(0.5, (0, 0));
    c.view.scroll_to(100, 5000);
    tool(&mut c, Tool::Box);
    drag(&mut c, (50.0, 62.0), (150.0, 112.0));
    let origin = c.view.origin();
    let expected = |x: f64, y: f64| Point {
        x: ((x - f64::from(origin.0) + 100.0) / 0.5) as i32,
        y: ((y - f64::from(origin.1) + 5000.0) / 0.5) as i32,
    };
    let shapes = c.editor.document().annotations();
    assert_eq!(
        shapes[0].shape,
        Shape::Box(Rect::spanning(expected(50.0, 62.0), expected(150.0, 112.0)))
    );
}

#[test]
fn a_stroke_draws_again_only_what_it_touches_of_a_long_picture() {
    let mut c = canvas(WIDTH, HEIGHT);
    c.view.set_zoom(1.0, (0, 0));
    c.view.scroll_to(0, 12_000);
    paint(&mut c);
    let kept = c.tiles.bytes();
    tool(&mut c, Tool::Pen);
    c.pointer(Pointer::Down, 100.0, 100.0, 1.0);
    c.pointer(Pointer::Move, 160.0, 130.0, 1.0);
    let (scene, text) = c.editor.scene();
    let dirty = c.tracker.changed(scene, text).expect("followed");
    let (scene, text) = c.editor.scene();
    let drawn = c.tiles.update(scene, &dirty, text).expect("drawn");
    assert!(drawn > 0 && drawn < 100 * 100, "{drawn} pixels drawn");
    assert_eq!(c.tiles.bytes(), kept);
    assert_eq!(paint(&mut c), painted_anew(&mut c));
    assert_eq!(
        c.editor.base().bgra()[0],
        200,
        "the picture itself is as it was"
    );
}

#[test]
fn what_is_seen_stays_right_through_drawing_undo_and_zoom() {
    let mut c = canvas(800, 2000);
    for (zoom, what) in [(0.33, Tool::Arrow), (1.5, Tool::Hide), (0.75, Tool::Box)] {
        c.view.set_zoom(zoom, (0, 0));
        paint(&mut c);
        tool(&mut c, what);
        drag(&mut c, (40.0, 40.0), (220.0, 170.0));
        assert_eq!(paint(&mut c), painted_anew(&mut c), "{what:?} at {zoom}");
        c.act(Action::Undo);
        assert_eq!(paint(&mut c), painted_anew(&mut c), "undo of {what:?}");
        c.act(Action::Redo);
        assert_eq!(paint(&mut c), painted_anew(&mut c), "redo of {what:?}");
    }
    assert_eq!(c.editor.document().annotations().len(), 3);
}

#[test]
fn hide_is_solid_or_pixelated() {
    let mut c = canvas(400, 300);
    press(&mut c, Key::Char('B'));
    drag(&mut c, (40.0, 40.0), (120.0, 100.0));
    c.act(Action::Pixelate(true));
    press(&mut c, Key::Char(']'));
    drag(&mut c, (140.0, 40.0), (220.0, 100.0));
    let styles: Vec<_> = c
        .editor
        .document()
        .annotations()
        .iter()
        .filter_map(|a| match a.shape {
            Shape::Hide { style, .. } => Some(style),
            _ => None,
        })
        .collect();
    assert_eq!(styles, [HideStyle::Solid, HideStyle::Pixelate { cell: 20 }]);
}

#[test]
fn esc_goes_back_one_step_at_a_time() {
    let mut c = canvas(400, 300);
    tool(&mut c, Tool::Text);
    drag(&mut c, (50.0, 50.0), (50.0, 50.0));
    assert!(c.editor.typing());
    c.editor.set_text("\u{110}\u{1eb7}t ch\u{1ed7}".to_owned());
    assert_eq!(press(&mut c, Key::Escape), Asked::Nothing);
    assert!(!c.editor.typing());
    assert_eq!(c.editor.document().annotations().len(), 1);
    assert!(c.unsaved());
    tool(&mut c, Tool::Box);
    drag(&mut c, (100.0, 100.0), (180.0, 160.0));
    drag(&mut c, (100.0, 130.0), (100.0, 130.0));
    assert!(c.editor.has_selection());
    assert_eq!(press(&mut c, Key::Escape), Asked::Nothing);
    assert!(!c.editor.has_selection());
    assert_eq!(c.prefs().tool, Tool::Box, "the tool is no step");
    assert_eq!(press(&mut c, Key::Escape), Asked::Close);
}

#[test]
fn keys_copy_save_delete_and_scroll() {
    let mut c = canvas(400, 3000);
    assert_eq!(press(&mut c, Key::Enter), Asked::Copy);
    assert_eq!(c.key(Key::Char('S'), false, true, 1.0), Asked::Save);
    press(&mut c, Key::Down);
    assert_eq!(c.view.scroll.1, 40, "nothing selected: the arrows scroll");
    tool(&mut c, Tool::Box);
    drag(&mut c, (50.0, 50.0), (150.0, 150.0));
    drag(&mut c, (50.0, 100.0), (50.0, 100.0));
    assert!(c.editor.has_selection());
    press(&mut c, Key::Delete);
    assert!(c.editor.document().annotations().is_empty());
}

#[test]
fn an_applied_crop_moves_the_view_and_the_overview_and_can_be_undone() {
    let mut c = canvas(WIDTH, HEIGHT);
    c.follow();
    c.start_crop();
    c.key(Key::Up, true, true, 1.0);
    c.key(Key::Left, true, true, 1.0);
    let before = c.editor.document().crop();
    assert_eq!(press(&mut c, Key::Enter), Asked::Nothing);
    let after = c.editor.document().crop();
    assert_eq!((after.width, after.height), (WIDTH - 10, HEIGHT - 10));
    assert!(c.follow(), "the crop changed");
    assert_eq!(c.view.picture, (after.width, after.height));
    assert_eq!(c.overview_room, (0, 0), "painted again");
    assert!(c.unsaved());
    c.act(Action::Undo);
    assert_eq!(c.editor.document().crop(), before);
    // Esc while cropping gives the frame up
    c.start_crop();
    c.key(Key::Up, false, true, 1.0);
    press(&mut c, Key::Escape);
    assert_eq!(c.editor.document().crop(), before);
}

#[test]
fn a_crop_by_pointer_stays_on_the_picture() {
    let mut c = canvas(400, 300);
    c.start_crop();
    let origin = c.view.origin();
    let corner = (f64::from(origin.0), f64::from(origin.1));
    drag(&mut c, corner, (corner.0 + 100.0, corner.1 + 50.0));
    c.apply_crop();
    assert_eq!(
        c.editor.document().crop(),
        Rect::from_edges(100, 50, 400, 300)
    );
    let picture = c.editor.document().picture();
    let plain = Document::new(picture.width, picture.height, 100).expect("a picture");
    assert_eq!(c.editor.document().picture(), plain.picture());
}

#[test]
fn it_opens_drawing_and_a_long_picture_with_the_hand() {
    let mut short = canvas(400, 300);
    assert!(!short.hand);
    assert_eq!(short.prefs().tool, Tool::Arrow);
    let origin = short.view.origin();
    let from = (f64::from(origin.0) + 20.0, f64::from(origin.1) + 20.0);
    drag(&mut short, from, (from.0 + 80.0, from.1 + 50.0));
    assert_eq!(
        short.editor.document().annotations().len(),
        1,
        "the first drag draws"
    );

    let long = |prefs: Prefs, long: bool| {
        let mut shot = shot(300, 2000);
        shot.long = long;
        Canvas::new(shot, prefs)
    };
    assert!(long(Prefs::default(), true).hand);
    let cropping = Prefs {
        tool: Tool::Crop,
        ..Prefs::default()
    };
    assert_eq!(long(cropping, false).prefs().tool, Tool::Arrow);
    let boxing = Prefs {
        tool: Tool::Box,
        ..Prefs::default()
    };
    assert_eq!(long(boxing, false).prefs().tool, Tool::Box);
}

#[test]
fn hand_crop_resize_pin_and_read_have_keys() {
    let mut c = canvas(400, 300);
    press(&mut c, Key::Char('G'));
    assert!(c.hand);
    press(&mut c, Key::Char('P'));
    assert!(!c.hand, "a drawing tool takes over");
    assert_eq!(c.prefs().tool, Tool::Pen);
    press(&mut c, Key::Char('C'));
    assert!(matches!(c.mode, Mode::Crop(_)));
    press(&mut c, Key::Char('S'));
    assert!(matches!(c.mode, Mode::Resize(_)));
    press(&mut c, Key::Escape);
    assert!(matches!(c.mode, Mode::Draw));
    assert_eq!(c.key(Key::Char('P'), false, true, 1.0), Asked::Pin);
    assert_eq!(c.key(Key::Char('T'), false, true, 1.0), Asked::Read);
}

#[test]
fn the_hand_drags_the_view_and_stops_at_the_edges() {
    let mut c = canvas(800, 2000);
    c.view.set_zoom(1.0, (0, 0));
    c.view.scroll_to(0, 0);
    c.pan(Pointer::Down, 300.0, 300.0);
    c.pan(Pointer::Move, 250.0, 200.0);
    assert_eq!(c.view.scroll, (50, 100));
    c.pan(Pointer::Move, 5000.0, 5000.0);
    assert_eq!(c.view.scroll, (0, 0));
    c.pan(Pointer::Move, -50_000.0, -50_000.0);
    let seen = c.view.seen();
    assert_eq!(c.view.scroll, (800 - seen.0, 2000 - seen.1));
    c.pan(Pointer::Up, 0.0, 0.0);
    c.pan(Pointer::Move, 300.0, 300.0);
    assert_eq!(c.view.scroll, (800 - seen.0, 2000 - seen.1), "let go");
    assert!(c.editor.document().annotations().is_empty());
}

#[test]
fn a_resize_is_one_undoable_step_and_drawing_goes_on() {
    let mut c = canvas(400, 300);
    tool(&mut c, Tool::Box);
    c.start_resize();
    c.resize_percent(50);
    assert_eq!(press(&mut c, Key::Enter), Asked::Nothing);
    assert_eq!(c.editor.document().output_size(), (200, 150));
    assert!(c.follow(), "the view is of the new size");
    assert_eq!(c.view.picture, (200, 150));
    assert!(c.unsaved());
    // a drag on the smaller picture lands on the same content
    let origin = c.view.origin();
    let at = |x: f64, y: f64| (f64::from(origin.0) + x, f64::from(origin.1) + y);
    drag(&mut c, at(10.0, 10.0), at(60.0, 40.0));
    assert_eq!(
        c.editor.document().annotations()[0].shape,
        Shape::Box(Rect::from_edges(20, 20, 121, 81))
    );
    assert_eq!(paint(&mut c), painted_anew(&mut c));
    // a crop afterwards keeps the scale
    c.start_crop();
    c.key(Key::Left, true, true, 1.0);
    c.apply_crop();
    assert_eq!(c.editor.document().output_size(), (195, 150));
    c.act(Action::Undo);
    c.act(Action::Undo);
    c.act(Action::Undo);
    assert_eq!(c.editor.document().output_size(), (400, 300));
    assert!(!c.unsaved());
    // a size that cannot be had stays in the panel
    c.start_resize();
    c.resize_typed(Side::Width, "40000".to_owned());
    press(&mut c, Key::Enter);
    assert!(matches!(c.mode, Mode::Resize(_)));
}
