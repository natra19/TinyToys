use super::*;
use crate::capture::geometry::Handle;

fn p(x: i32, y: i32) -> Point {
    Point { x, y }
}

fn r(left: i64, top: i64, right: i64, bottom: i64) -> Rect {
    Rect::from_edges(left, top, right, bottom)
}

fn doc() -> Document {
    Document::new(800, 600, 100).expect("document")
}

fn text_size(text: &str, px: u32) -> (u32, u32) {
    (text.len() as u32 * px / 2, px)
}

fn number(d: &mut Document, x: i32) -> ShapeId {
    d.add(Shape::Number { at: p(x, 10) }, Style::default())
        .expect("number")
}

#[test]
fn numbers_count_up_and_later_ones_renumber_when_one_goes() {
    let mut d = doc();
    let ids: Vec<ShapeId> = (0..4).map(|i| number(&mut d, i)).collect();
    d.add(Shape::Box(r(0, 0, 9, 9)), Style::default());
    let shown = |d: &Document| {
        ids.iter()
            .filter(|&&id| d.get(id).is_some())
            .map(|&id| d.number_of(id))
            .collect::<Vec<_>>()
    };
    assert_eq!(shown(&d), [1, 2, 3, 4]);
    d.remove(ids[1]);
    assert_eq!(shown(&d), [1, 2, 3]);
    // Restacking does not renumber.
    d.reorder(ids[3], 0);
    assert_eq!(d.number_of(ids[3]), 3);
    d.undo();
    d.undo();
    assert_eq!(shown(&d), [1, 2, 3, 4]);
    let draft = d
        .draft(None, Shape::Number { at: p(1, 1) }, Style::default())
        .expect("draft");
    assert_eq!(d.number_of(draft.id), 5);
}

#[test]
fn a_click_or_an_empty_text_adds_nothing() {
    let mut d = doc();
    let style = Style::default();
    for shape in [
        Shape::Arrow {
            from: p(5, 5),
            to: p(7, 6),
        },
        Shape::Box(r(5, 5, 6, 40)),
        Shape::Highlight(r(900, 900, 950, 950)),
        Shape::Pen([p(1, 1), p(1, 1)].into()),
        Shape::Text {
            at: p(1, 1),
            text: " \n ".into(),
        },
    ] {
        assert_eq!(d.add(shape.clone(), style), None, "{shape:?}");
    }
    assert!(!d.can_undo());
}

#[test]
fn shapes_stay_on_the_picture() {
    let mut d = doc();
    let style = Style::default();
    let id = d
        .add(Shape::Box(r(-50, -50, 100, 100)), style)
        .expect("box");
    assert_eq!(d.get(id).expect("box").shape, Shape::Box(r(0, 0, 100, 100)));
    assert!(d.move_by(id, -10, 9999));
    assert_eq!(
        d.get(id).expect("box").shape,
        Shape::Box(r(0, 500, 100, 600))
    );
    assert!(!d.move_by(id, -10, 10));
}

#[test]
fn a_thin_pixelated_area_grows_to_a_whole_cell() {
    let mut d = Document::new(800, 600, 200).expect("document");
    let style = HideStyle::Pixelate { cell: 1 };
    let shape = Shape::Hide {
        area: r(790, 10, 800, 13),
        style,
    };
    let id = d.add(shape, Style::default()).expect("hide");
    let Shape::Hide { area, .. } = d.get(id).expect("hide").shape else {
        panic!("not a hide");
    };
    assert_eq!(area, r(776, 10, 800, 34));
}

#[test]
fn a_long_pen_path_is_thinned_and_keeps_its_ends() {
    let mut d = doc();
    let points: Vec<Point> = (0..50_000).map(|i| p(i % 800, i / 800)).collect();
    let (first, last) = (points[0], points[points.len() - 1]);
    let id = d
        .add(Shape::Pen(points.into()), Style::default())
        .expect("pen");
    let Shape::Pen(kept) = &d.get(id).expect("pen").shape else {
        panic!("not a pen");
    };
    assert!(kept.len() <= MAX_PEN_POINTS);
    assert_eq!((kept[0], kept[kept.len() - 1]), (first, last));
}

#[test]
fn a_hit_finds_the_topmost_shape_and_only_the_outline_of_a_box() {
    let mut d = doc();
    let style = Style::default();
    let line = d
        .add(
            Shape::Line {
                from: p(0, 100),
                to: p(400, 100),
            },
            style,
        )
        .expect("line");
    let boxed = d.add(Shape::Box(r(100, 50, 300, 250)), style).expect("box");
    let text = d
        .add(
            Shape::Text {
                at: p(500, 300),
                text: "abcd".into(),
            },
            style,
        )
        .expect("text");
    let mut extent = text_size;
    let mut hit = |x, y| d.hit(p(x, y), 4, &mut extent);
    assert_eq!(hit(50, 106), Some(line));
    assert_eq!(hit(50, 108), None);
    assert_eq!(hit(100, 100), Some(boxed));
    assert_eq!(hit(200, 100), Some(line));
    assert_eq!(hit(200, 200), None);
    assert_eq!(hit(520, 310), Some(text));
    assert_eq!(hit(575, 310), None);
    d.set_crop(r(0, 0, 400, 300));
    assert_eq!(d.hit(p(520, 310), 4, &mut extent), None);
}

#[test]
fn grips_resize_boxes_and_move_the_ends_of_arrows() {
    let picture = r(0, 0, 800, 600);
    let arrow = Shape::Arrow {
        from: p(10, 10),
        to: p(100, 100),
    };
    assert_eq!(
        arrow.dragged(Grip::End, p(40, 50), picture),
        Shape::Arrow {
            from: p(10, 10),
            to: p(40, 50)
        }
    );
    let boxed = Shape::Box(r(10, 10, 100, 100));
    assert_eq!(boxed.grips().len(), 8);
    assert_eq!(
        boxed.dragged(Grip::Side(Handle::Right), p(199, 0), picture),
        Shape::Box(r(10, 10, 200, 100))
    );
    assert_eq!(boxed.dragged(Grip::Start, p(0, 0), picture), boxed);
}

/// The part of a document a user sees.
fn state(d: &Document) -> (Vec<Annotation>, Rect) {
    (d.annotations().to_vec(), d.crop())
}

/// xorshift64, so a failure can be repeated.
struct Seeded(u64);

impl Seeded {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }

    fn point(&mut self) -> Point {
        p(self.below(800) as i32, self.below(600) as i32)
    }
}

fn random_change(d: &mut Document, seed: &mut Seeded) -> bool {
    let ids: Vec<ShapeId> = d.annotations().iter().map(|a| a.id).collect();
    let pick = ids
        .get(seed.below(ids.len().max(1) as u64) as usize)
        .copied();
    let (a, b) = (seed.point(), seed.point());
    let style = Style {
        colour: [Colour::Red, Colour::Blue, Colour::Black][seed.below(3) as usize],
        width: [Width::Thin, Width::Thick][seed.below(2) as usize],
        ..Style::default()
    };
    let shape = match seed.below(5) {
        0 => Shape::Arrow { from: a, to: b },
        1 => Shape::Box(Rect::spanning(a, b)),
        2 => Shape::Pen([a, b, seed.point()].into()),
        3 => Shape::Number { at: a },
        _ => Shape::Hide {
            area: Rect::spanning(a, b),
            style: HideStyle::Solid,
        },
    };
    match (seed.below(7), pick) {
        (1, Some(id)) => d.remove(id),
        (2, Some(id)) => d.move_by(id, a.x - 400, a.y - 300),
        (3, Some(id)) => d.restyle(id, style),
        (4, Some(id)) => d.set_shape(id, shape),
        (5, Some(id)) => d.reorder(id, seed.below(ids.len() as u64) as usize),
        (6, _) => d.set_crop(Rect::spanning(a, b)),
        _ => d.add(shape, style).is_some(),
    }
}

#[test]
fn undo_and_redo_replay_every_state() {
    let mut seed = Seeded(0x5EED_CA97);
    for _ in 0..40 {
        let mut d = doc();
        let mut states = vec![state(&d)];
        while states.len() < 60 {
            if random_change(&mut d, &mut seed) {
                states.push(state(&d));
            }
        }
        for wanted in states.iter().rev().skip(1) {
            assert!(d.undo());
            assert_eq!(&state(&d), wanted);
        }
        assert!(!d.undo());
        for wanted in states.iter().skip(1) {
            assert!(d.redo());
            assert_eq!(&state(&d), wanted);
        }
        assert!(!d.redo());
        d.undo();
        assert!(
            d.add(Shape::Number { at: p(1, 1) }, Style::default())
                .is_some()
        );
        assert!(!d.can_redo(), "a new change forgets what was undone");
    }
}

#[test]
fn history_keeps_the_newest_steps_only() {
    let mut d = doc();
    for i in 0..(MAX_STEPS + 50) {
        number(&mut d, i as i32);
    }
    let mut steps = 0;
    while d.undo() {
        steps += 1;
    }
    assert_eq!(steps, MAX_STEPS);
    assert_eq!(d.annotations().len(), 50);
}

#[test]
fn a_resize_is_one_step_and_later_crops_keep_the_scale() {
    let mut d = Document::new(400, 300, 100).expect("a picture");
    assert_eq!(d.output_size(), (400, 300));
    assert_eq!(d.resize(200, 150), Ok(true));
    assert!(d.is_resized());
    assert_eq!(d.output_size(), (200, 150));
    assert_eq!(d.resize(200, 150), Ok(false), "the same size is no step");
    assert!(d.set_crop(r(0, 0, 200, 100)));
    assert_eq!(d.output_size(), (100, 50));
    // shapes stay in pixels of the base picture
    number(&mut d, 7);
    assert!(matches!(d.annotations()[0].shape, Shape::Number { at } if at == p(7, 10)));
    assert!(d.undo() && d.undo() && d.undo());
    assert_eq!(d.output_size(), (400, 300));
    assert!(!d.is_resized() && !d.can_undo());
    assert!(d.redo());
    assert_eq!(d.output_size(), (200, 150));
}

#[test]
fn the_crop_is_taken_first_and_its_own_size_is_no_resize() {
    let mut d = Document::new(400, 300, 100).expect("a picture");
    d.set_crop(r(0, 0, 100, 60));
    assert_eq!(d.resize(33, 20), Ok(true));
    assert_eq!(d.output_size(), (33, 20), "exactly what was asked for");
    assert_eq!(d.resize(100, 60), Ok(true));
    assert!(!d.is_resized());
    // the sides need not keep their proportions
    assert_eq!(d.resize(300, 30), Ok(true));
    assert_eq!(d.output_size(), (300, 30));
}

#[test]
fn a_size_is_refused_outside_the_limits() {
    let mut d = Document::new(400, 300, 100).expect("a picture");
    assert_eq!(d.resize(0, 10), Err(ResizeError::TooSmall));
    assert_eq!(d.resize(30_001, 10), Err(ResizeError::TooLarge));
    assert_eq!(d.resize(10, 30_001), Err(ResizeError::TooLarge));
    assert_eq!(d.resize(20_000, 5_001), Err(ResizeError::TooLarge));
    assert_eq!(check_size(20_000, 5_000), Ok(()));
    assert_eq!(check_size(1, 1), Ok(()));
    assert!(!d.can_undo());
}

#[test]
fn ellipse_and_curve_have_distinct_hit_areas_and_stable_seeds() {
    let mut d = doc();
    let id = d
        .add(Shape::Ellipse(r(10, 10, 110, 60)), Style::default())
        .expect("ellipse");
    assert_eq!(d.get(id).expect("ellipse").grips().len(), 8);
    assert_eq!(d.hit(p(60, 35), 2, &mut text_size), None);
    assert_eq!(d.hit(p(10, 35), 2, &mut text_size), Some(id));
    let arrow = d
        .add(
            Shape::Arrow {
                from: p(10, 200),
                to: p(210, 200),
            },
            Style {
                variant: Variant::Curve,
                ..Style::default()
            },
        )
        .expect("arrow");
    let a = d.get(arrow).expect("arrow");
    assert_eq!(a.bend_at(p(110, 160)), -20);
    assert_eq!(a.grips()[2], (Grip::Bend, p(110, 160)));
    assert_eq!(d.hit(p(110, 160), 1, &mut text_size), Some(arrow));
    let seed = a.sketch_seed();
    assert_ne!(seed, d.get(id).expect("ellipse").sketch_seed());
    d.move_by(arrow, 1, 1);
    d.undo();
    assert_eq!(seed, d.get(arrow).expect("arrow").sketch_seed());
}
