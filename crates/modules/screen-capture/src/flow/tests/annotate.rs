use tt_core::capture::Picture;
use tt_core::capture::document::{Colour, HideStyle, Shape, Width};

use super::*;
use crate::annotate::Tool;
use crate::render::{TextCache, export};

/// A 400 by 300 selection at 100,100 in annotate mode.
fn drawing() -> Flow {
    let mut flow = flow();
    drag(&mut flow, at(100, 100), at(499, 399));
    char_of(&mut flow, 'A');
    assert!(flow.chrome().bar.is_some());
    flow
}

fn shapes(flow: &mut Flow) -> Vec<Shape> {
    let shot = flow.shot(TAKEN).expect("a shot");
    let all = shot.document.annotations();
    all.iter().map(|a| a.shape.clone()).collect()
}

fn output(flow: &mut Flow) -> Picture {
    let shot = flow.shot(TAKEN).expect("a shot");
    let mut cache = TextCache::new(FakeDesk::default().raster());
    export(&shot.base, &shot.document, &mut cache).expect("rendered")
}

fn control(flow: &mut Flow, c: char) -> Step {
    flow.handle(Input::Key {
        key: Key::Char(c),
        shift: false,
        control: true,
    })
}

#[test]
fn an_arrow_is_drawn_undone_and_redone_and_reaches_the_overlay() {
    let mut flow = drawing();
    flow.take_patches();
    drag(&mut flow, at(150, 150), at(250, 150));
    assert!(!flow.take_patches().is_empty());
    assert!(matches!(shapes(&mut flow)[..], [Shape::Arrow { .. }]));
    let drawn = output(&mut flow);
    control(&mut flow, 'Z');
    assert!(shapes(&mut flow).is_empty());
    assert_ne!(output(&mut flow).bgra(), drawn.bgra());
    control(&mut flow, 'Y');
    assert_eq!(output(&mut flow).bgra(), drawn.bgra());
}

#[test]
fn every_tool_draws_its_shape_and_numbers_count_up() {
    let mut flow = drawing();
    for (c, from, to) in [
        ('R', at(110, 110), at(160, 150)),
        ('L', at(170, 110), at(220, 150)),
        ('P', at(230, 110), at(260, 150)),
        ('H', at(270, 110), at(320, 150)),
        ('B', at(330, 110), at(380, 150)),
        ('N', at(400, 120), at(400, 120)),
        ('N', at(440, 120), at(440, 120)),
    ] {
        char_of(&mut flow, c);
        drag(&mut flow, from, to);
    }
    let all = shapes(&mut flow);
    assert!(
        matches!(
            all[..],
            [
                Shape::Box(_),
                Shape::Line { .. },
                Shape::Pen(_),
                Shape::Highlight(_),
                Shape::Hide {
                    style: HideStyle::Solid,
                    ..
                },
                Shape::Number { .. },
                Shape::Number { .. },
            ]
        ),
        "{all:?}"
    );
}

#[test]
fn a_hidden_area_is_not_in_the_output() {
    let mut flow = drawing();
    char_of(&mut flow, 'B');
    drag(&mut flow, at(100, 100), at(159, 139));
    let picture = output(&mut flow);
    assert_eq!(picture.bgra()[0..4], [0x18, 0x14, 0x11, 0xFF]);
    // pixelated: shades of one colour, nothing of the pixels
    char_of(&mut flow, 'V');
    click(&mut flow, at(120, 120));
    flow.handle(Input::Do(Action::Pixelate(true)));
    let all = shapes(&mut flow);
    assert!(matches!(
        all[..],
        [Shape::Hide {
            style: HideStyle::Pixelate { .. },
            ..
        }]
    ));
}

#[test]
fn a_selected_shape_moves_restyles_and_is_deleted() {
    let mut flow = drawing();
    char_of(&mut flow, 'R');
    drag(&mut flow, at(150, 150), at(199, 199));
    char_of(&mut flow, 'V');
    // by its outline
    drag(&mut flow, at(150, 170), at(170, 180));
    let shot = flow.shot(TAKEN).expect("a shot");
    let Shape::Box(moved) = shot.document.annotations()[0].shape else {
        panic!("a box");
    };
    assert_eq!(moved, rect(70, 60, 50, 50));
    char_of(&mut flow, '5');
    char_of(&mut flow, ']');
    key_of(&mut flow, Key::Right);
    let shot = flow.shot(TAKEN).expect("a shot");
    let style = shot.document.annotations()[0].style;
    assert_eq!((style.colour, style.width), (Colour::Blue, Width::Thick));
    assert!(matches!(shot.document.annotations()[0].shape, Shape::Box(r) if r.origin.x == 71));
    key_of(&mut flow, Key::Delete);
    assert!(shapes(&mut flow).is_empty());
}

#[test]
fn the_crop_tool_changes_the_selection_and_undo_brings_it_back() {
    let mut flow = drawing();
    char_of(&mut flow, 'C');
    drag(&mut flow, at(200, 200), at(299, 249));
    assert_eq!(selected(&flow), Some(rect(200, 200, 100, 50)));
    control(&mut flow, 'Z');
    assert_eq!(selected(&flow), Some(rect(100, 100, 400, 300)));
}

#[test]
fn typed_text_arrives_intact_when_a_tool_is_changed() {
    let mut flow = drawing();
    char_of(&mut flow, 'T');
    click(&mut flow, at(150, 150));
    let text = flow.chrome().text.expect("a text box");
    assert_eq!(text.rect, rect(150, 150, 350, 250));
    assert!(flow.typing());
    let typed = "\u{110}\u{1eb7}t ch\u{1ed7} tr\u{1b0}\u{1edb}c th\u{1ee9} S\u{e1}u";
    flow.handle(Input::Text(typed.to_owned()));
    flow.handle(Input::Do(Action::Tool(Tool::Arrow)));
    assert!(!flow.typing());
    let all = shapes(&mut flow);
    assert!(matches!(&all[..], [Shape::Text { text, .. }] if text == typed));
    // the same text is edited again, not doubled
    flow.handle(Input::Do(Action::Tool(Tool::Text)));
    click(&mut flow, at(152, 152));
    assert_eq!(flow.chrome().text.expect("a text box").initial, typed);
    flow.handle(Input::Text(String::new()));
    flow.handle(Input::Do(Action::TextDone));
    assert!(shapes(&mut flow).is_empty(), "an emptied text is gone");
}

#[test]
fn text_still_open_is_part_of_what_is_copied() {
    let mut flow = drawing();
    char_of(&mut flow, 'T');
    click(&mut flow, at(150, 150));
    flow.handle(Input::Text("ok".to_owned()));
    assert_eq!(
        flow.handle(Input::Do(Action::Copy)),
        Step::Finish(Finish::Copy)
    );
    assert_eq!(shapes(&mut flow).len(), 1);
}

#[test]
fn esc_goes_text_tool_annotate_question_selection_screen_closed() {
    let mut flow = drawing();
    char_of(&mut flow, 'T');
    click(&mut flow, at(150, 150));
    flow.handle(Input::Text("a".to_owned()));
    // text
    assert_eq!(esc(&mut flow), Step::Stay);
    assert!(!flow.typing() && flow.has_drawings());
    // tool
    esc(&mut flow);
    assert_eq!(flow.prefs().tool, Tool::Select);
    // annotate: back to the selection, drawings kept
    esc(&mut flow);
    assert!(matches!(
        flow.chrome().bar,
        Some(crate::toolbar::Bar::Selected(..))
    ));
    assert!(flow.has_drawings());
    // selection: asked first
    esc(&mut flow);
    assert!(flow.chrome().dialog.is_some());
    assert_eq!(key_of(&mut flow, Key::Enter), Step::Stay, "keeps");
    assert!(flow.chrome().dialog.is_none() && flow.has_drawings());
    esc(&mut flow);
    assert_eq!(esc(&mut flow), Step::Stay, "Esc keeps too");
    assert!(flow.has_drawings());
    esc(&mut flow);
    flow.take_patches();
    char_of(&mut flow, 'D');
    assert!(!flow.has_drawings());
    assert_eq!(selected(&flow), None);
    assert!(!flow.take_patches().is_empty(), "the pixels come back");
    assert_eq!(esc(&mut flow), Step::Close);
}

#[test]
fn closing_with_drawings_asks_and_done_keeps_them() {
    let mut flow = drawing();
    drag(&mut flow, at(150, 150), at(250, 250));
    flow.handle(Input::Do(Action::Done));
    assert!(flow.has_drawings());
    char_of(&mut flow, 'A');
    assert_eq!(flow.handle(Input::Do(Action::Cancel)), Step::Stay);
    assert!(flow.chrome().dialog.is_some());
    assert_eq!(flow.handle(Input::Do(Action::Discard)), Step::Close);
}

#[test]
fn a_selection_shrunk_after_drawing_keeps_the_shapes_where_they_were() {
    let mut flow = drawing();
    char_of(&mut flow, 'L');
    drag(&mut flow, at(150, 150), at(450, 150));
    esc(&mut flow);
    esc(&mut flow);
    // the right edge, to 299
    drag(&mut flow, at(499, 249), at(299, 249));
    assert_eq!(selected(&flow), Some(rect(100, 100, 200, 300)));
    let shot = flow.shot(TAKEN).expect("a shot");
    assert_eq!(shot.document.crop(), rect(0, 0, 200, 300));
    assert!(
        shot.base.width() > 350,
        "the base holds what the line reaches"
    );
    assert!(matches!(
        shot.document.annotations()[0].shape,
        Shape::Line { to, .. } if to.x == 350
    ));
    assert_eq!(output(&mut flow).width(), 200);
}

#[test]
fn a_window_capture_with_drawings_keeps_its_place() {
    let mut flow = flow();
    char_of(&mut flow, '2');
    click(&mut flow, at(120, 130));
    char_of(&mut flow, 'A');
    drag(&mut flow, at(150, 150), at(250, 250));
    esc(&mut flow);
    esc(&mut flow);
    key_of(&mut flow, Key::Right);
    assert_eq!(selected(&flow), Some(rect(100, 100, 300, 200)));
    let shot = flow.shot(TAKEN).expect("a shot");
    assert_eq!(shot.base.bgra()[0..4], [7, 8, 9, 255]);
}
