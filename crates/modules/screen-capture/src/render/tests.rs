mod measure;
mod resize;
mod samples;
mod styles;

use super::*;
use tt_core::capture::document::{Colour, HideStyle, ShapeId, Style, TextMask, TextRaster, Width};

/// A 3 × 5 figure font and solid letters, `px` high. Enough to place and colour text.
pub(super) struct BlockFont;

const DIGITS: [u16; 10] = [
    0b111_101_101_101_111,
    0b010_110_010_010_111,
    0b111_001_111_100_111,
    0b111_001_111_001_111,
    0b101_101_111_001_001,
    0b111_100_111_001_111,
    0b111_100_111_101_111,
    0b111_001_001_001_001,
    0b111_101_111_101_111,
    0b111_101_111_001_111,
];

impl TextRaster for BlockFont {
    fn rasterise(&mut self, text: &str, px: u32) -> Option<TextMask> {
        let unit = (px / 7).max(1);
        let advance = 4 * unit;
        let width = advance * text.chars().count() as u32;
        let height = 7 * unit;
        let mut coverage = vec![0; (width * height) as usize];
        for (n, c) in text.chars().enumerate() {
            let bits = match c.to_digit(10) {
                Some(d) => DIGITS[d as usize],
                None if c == ' ' => 0,
                None => 0x7FFF,
            };
            for y in 0..5 * unit {
                for x in 0..3 * unit {
                    let bit = 14 - (y / unit * 3 + x / unit);
                    if bits >> bit & 1 == 1 {
                        let at = (y + unit) * width + n as u32 * advance + x + unit / 2;
                        coverage[at as usize] = 255;
                    }
                }
            }
        }
        TextMask::new(width, height, coverage)
    }
}

pub(super) fn text() -> TextCache {
    TextCache::new(Box::new(BlockFont))
}

pub(super) fn p(x: i32, y: i32) -> Point {
    Point { x, y }
}

pub(super) fn r(left: i64, top: i64, right: i64, bottom: i64) -> Rect {
    Rect::from_edges(left, top, right, bottom)
}

const WHITE: [u8; 4] = [255, 255, 255, 255];
/// Red, blue first.
const RED: [u8; 4] = [0x4B, 0x29, 0xFF, 255];
const BLACK: [u8; 4] = [0x18, 0x14, 0x11, 255];

pub(super) fn filled(width: u32, height: u32, pixel: [u8; 4]) -> Picture {
    Picture::new(width, height, pixel.repeat((width * height) as usize)).expect("picture")
}

/// Every pixel different from its neighbours, like fine print.
fn noise(width: u32, height: u32, seed: u32) -> Picture {
    let bytes = (0..width * height)
        .flat_map(|i| {
            let v = i.wrapping_add(seed).wrapping_mul(2_654_435_761);
            [(v >> 24) as u8, (v >> 16) as u8, (v >> 8) as u8, 255]
        })
        .collect();
    Picture::new(width, height, bytes).expect("picture")
}

fn at(picture: &Picture, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * picture.width() + x) * 4) as usize;
    picture.bgra()[i..i + 4].try_into().expect("pixel")
}

fn document(picture: &Picture) -> Document {
    Document::new(picture.width(), picture.height(), 100).expect("document")
}

fn flat(base: &Picture, document: &Document) -> Picture {
    export(base, document, &mut text()).expect("export")
}

fn add(document: &mut Document, shape: Shape) -> ShapeId {
    document.add(shape, Style::default()).expect("shape")
}

#[test]
fn without_shapes_the_export_is_the_base_bit_for_bit_and_crop_cuts_it() {
    let mut base = noise(40, 30, 1);
    // Translucent pixels with colours a premultiplication would lose.
    base.bgra_mut()[..8].copy_from_slice(&[200, 100, 50, 3, 9, 9, 9, 0]);
    let mut d = document(&base);
    assert_eq!(flat(&base, &d), base);
    add(&mut d, Shape::Highlight(r(20, 20, 30, 30)));
    let out = flat(&base, &d);
    assert_eq!(out.bgra()[..8], base.bgra()[..8]);
    d.set_crop(r(10, 5, 14, 8));
    let out = flat(&base, &d);
    assert_eq!((out.width(), out.height()), (4, 3));
    assert_eq!(at(&out, 0, 0), at(&base, 10, 5));
}

#[test]
fn simple_shapes_paint_exact_pixels() {
    let base = filled(100, 60, WHITE);
    let mut d = document(&base);
    add(
        &mut d,
        Shape::Line {
            from: p(10, 10),
            to: p(50, 10),
        },
    );
    add(&mut d, Shape::Highlight(r(60, 5, 70, 15)));
    add(&mut d, Shape::Box(r(10, 30, 50, 50)));
    add(
        &mut d,
        Shape::Hide {
            area: r(60, 30, 70, 40),
            style: HideStyle::Solid,
        },
    );
    let out = flat(&base, &d);
    // A medium line is 4 px: rows 8 to 11.
    for y in 5..16 {
        let wanted = if (8..12).contains(&y) { RED } else { WHITE };
        assert_eq!(at(&out, 30, y), wanted, "line row {y}");
    }
    // Multiply on white preserves black lettering.
    assert_eq!(at(&out, 60, 5), [161, 144, 255, 255]);
    assert_eq!(at(&out, 70, 5), WHITE);
    // A medium outline is 4 px, centred on the edge of the box.
    for x in 5..16 {
        let wanted = if (8..12).contains(&x) { RED } else { WHITE };
        assert_eq!(at(&out, x, 40), wanted, "box column {x}");
    }
    assert_eq!(at(&out, 30, 40), WHITE);
    assert_eq!(at(&out, 60, 30), BLACK);
    assert_eq!(at(&out, 69, 39), BLACK);
    assert_eq!(at(&out, 70, 39), WHITE);
}

#[test]
fn a_number_badge_has_a_white_ring_and_its_figure() {
    let base = filled(60, 60, [128, 128, 128, 255]);
    let mut d = document(&base);
    add(&mut d, Shape::Number { at: p(30, 30) });
    let out = flat(&base, &d);
    // Radius 13 with a 2 px ring centred on it: white from 12 to 14 pixels out.
    assert_eq!(at(&out, 43, 30), WHITE);
    assert_eq!(at(&out, 40, 30), RED);
    assert_eq!(at(&out, 46, 30), [128, 128, 128, 255]);
    let dark_inside = (22..39)
        .flat_map(|x| (22..39).map(move |y| (x, y)))
        .filter(|&(x, y)| at(&out, x, y) == [0, 0, 0, 255])
        .count();
    assert!(dark_inside > 10, "no figure: {dark_inside}");
}

#[test]
fn text_is_painted_in_the_colour_through_the_mask() {
    let base = filled(80, 40, WHITE);
    let mut d = document(&base);
    let style = Style {
        colour: Colour::Blue,
        width: Width::Medium,
        ..Style::default()
    };
    let shape = Shape::Text {
        at: p(10, 10),
        text: "a".into(),
    };
    d.add(shape, style).expect("text");
    let out = flat(&base, &d);
    let mask = BlockFont.rasterise("a", 26).expect("mask");
    for y in 0..mask.height() {
        for x in 0..mask.width() {
            let covered = mask.coverage()[(y * mask.width() + x) as usize] == 255;
            let wanted = if covered {
                [0xFF, 0x6B, 0x17, 255]
            } else {
                WHITE
            };
            assert_eq!(at(&out, 10 + x, 10 + y), wanted);
        }
    }
}

/// Two different secrets under the same hide must give outputs that differ in no more than the
/// cell averages; with a solid fill, in nothing.
#[test]
fn a_solid_hide_leaves_nothing_of_what_it_covers() {
    let area = r(8, 8, 56, 40);
    let outputs: Vec<Picture> = [1, 99]
        .map(|seed| {
            let mut base = filled(64, 48, WHITE);
            let secret = noise(48, 32, seed);
            for (y, row) in secret.bgra().as_chunks::<{ 48 * 4 }>().0.iter().enumerate() {
                let start = ((y + 8) * 64 + 8) * 4;
                base.bgra_mut()[start..start + row.len()].copy_from_slice(row);
            }
            let mut d = document(&base);
            let style = HideStyle::Solid;
            add(&mut d, Shape::Hide { area, style });
            flat(&base, &d)
        })
        .into();
    assert_eq!(outputs[0], outputs[1]);
}

fn pixelate(document: &mut Document, area: Rect) {
    let style = HideStyle::Pixelate { cell: 12 };
    add(document, Shape::Hide { area, style });
}

fn pixelated(base: &Picture, area: Rect) -> Picture {
    let mut d = document(base);
    pixelate(&mut d, area);
    flat(base, &d)
}

/// Columns in pairs `mean - d`, `mean + d`, with a different `d` everywhere: any such picture
/// has exactly the mean colour `mean`.
fn around(mean: [u8; 3], seed: u32) -> Picture {
    let mut picture = filled(64, 48, [mean[0], mean[1], mean[2], 255]);
    let (pixels, _) = picture.bgra_mut().as_chunks_mut::<8>();
    for (i, pair) in pixels.iter_mut().enumerate() {
        let d = (i as u32).wrapping_add(seed).wrapping_mul(2_654_435_761) % 40;
        for c in 0..3 {
            pair[c] -= d as u8;
            pair[c + 4] += d as u8;
        }
    }
    picture
}

#[test]
fn pixelation_takes_nothing_but_the_mean_colour_from_the_picture() {
    let mean = [200, 120, 60];
    let area = r(0, 0, 64, 48);
    let flat_colour = filled(64, 48, [mean[0], mean[1], mean[2], 255]);
    let wanted = pixelated(&flat_colour, area);
    for seed in [1, 77] {
        assert_ne!(around(mean, seed), flat_colour);
        assert_eq!(pixelated(&around(mean, seed), area), wanted);
    }
    assert_ne!(pixelated(&filled(64, 48, WHITE), area), wanted);
    // What lies under the area adds nothing either.
    let mut d = document(&flat_colour);
    add(
        &mut d,
        Shape::Line {
            from: p(5, 5),
            to: p(50, 30),
        },
    );
    pixelate(&mut d, area);
    assert_eq!(flat(&flat_colour, &d), wanted);
}

#[test]
fn a_small_difference_of_the_mean_does_not_show() {
    let area = r(0, 0, 64, 48);
    let of = |v: u8| pixelated(&filled(64, 48, [v, v, v, 255]), area);
    assert_eq!(of(236), of(212));
    assert_ne!(of(236), of(180));
}

#[test]
fn transparent_pixels_do_not_count_in_the_mean() {
    let mut half = filled(48, 48, [90, 140, 10, 255]);
    for pixel in half.bgra_mut().as_chunks_mut::<4>().0.iter_mut().step_by(2) {
        *pixel = [255, 0, 255, 0];
    }
    let area = r(0, 0, 48, 48);
    let wanted = pixelated(&filled(48, 48, [90, 140, 10, 255]), area);
    assert_eq!(pixelated(&half, area), wanted);
}

#[test]
fn cells_are_uniform_shades_that_stay_put_while_the_area_changes() {
    for colour in [WHITE, [0, 0, 0, 255], [128, 128, 128, 255]] {
        let base = filled(240, 120, colour);
        let out = pixelated(&base, r(5, 7, 200, 100));
        let cell = at(&out, 24, 24);
        for (x, y) in [(24, 24), (35, 35), (30, 27)] {
            assert_eq!(at(&out, x, y), cell);
        }
        let shades: std::collections::HashSet<u8> = (1..16)
            .flat_map(|i| (1..8).map(move |j| (i * 12, j * 12)))
            .map(|(x, y)| at(&out, x, y)[0])
            .collect();
        assert!(shades.len() > 20, "{colour:?}: {shades:?}");
        assert_eq!(at(&out, 4, 7), colour);
        assert_eq!(at(&out, 200, 99), colour);
        // Moved and resized, the pixels both areas cover are the same.
        let moved = pixelated(&base, r(9, 11, 230, 110));
        let both = r(9, 11, 200, 100);
        assert_eq!(part(&out, both), part(&moved, both));
    }
}

#[test]
fn a_hide_over_transparent_pixels_leaves_none_of_their_colour_bytes() {
    let base = filled(32, 32, [11, 22, 33, 0]);
    let mut d = document(&base);
    let style = HideStyle::Pixelate { cell: 12 };
    add(
        &mut d,
        Shape::Hide {
            area: r(0, 0, 24, 24),
            style,
        },
    );
    let out = flat(&base, &d);
    assert_eq!(at(&out, 5, 5), [0; 4]);
    assert_eq!(at(&out, 30, 30), [11, 22, 33, 0]);
}

fn busy_document(base: &Picture) -> Document {
    let mut d = document(base);
    let pixelate = HideStyle::Pixelate { cell: 16 };
    let shapes = [
        Shape::Hide {
            area: r(20, 20, 140, 90),
            style: pixelate,
        },
        Shape::Arrow {
            from: p(5, 190),
            to: p(250, 17),
        },
        Shape::Box(r(100, 60, 220, 160)),
        Shape::Pen([p(3, 3), p(90, 140), p(160, 40), p(290, 195)].into()),
        Shape::Highlight(r(40, 70, 260, 100)),
        Shape::Hide {
            area: r(120, 75, 180, 130),
            style: pixelate,
        },
        Shape::Number { at: p(128, 96) },
        Shape::Text {
            at: p(60, 120),
            text: "12 ab".into(),
        },
        Shape::Line {
            from: p(0, 0),
            to: p(299, 199),
        },
        Shape::Hide {
            area: r(200, 150, 240, 180),
            style: HideStyle::Solid,
        },
    ];
    for shape in shapes {
        add(&mut d, shape);
    }
    d
}

fn part(picture: &Picture, rect: Rect) -> Vec<u8> {
    copy_of(picture, rect).expect("copy")
}

#[test]
fn any_region_and_any_band_equal_the_same_pixels_of_the_full_render() {
    let base = noise(300, 200, 3);
    let d = busy_document(&base);
    let whole = flat(&base, &d);
    let scene = Scene {
        base: &base,
        document: &d,
        draft: None,
    };
    let mut cache = text();
    for step in 0..400u32 {
        let (x, y) = ((step * 37) % 290, (step * 91) % 190);
        let (w, h) = (1 + (step * 13) % 90, 1 + (step * 7) % 70);
        let area = r(x.into(), y.into(), (x + w).into(), (y + h).into())
            .intersect(d.picture())
            .expect("area");
        let got = render(scene, area, &mut cache).expect("render");
        assert_eq!(got.bgra(), part(&whole, area), "{area:?}");
    }
    let mut joined = Vec::new();
    export_bands(&base, &d, &mut cache, 7, |band| {
        joined.extend(band.into_bgra());
    })
    .expect("bands");
    assert_eq!(joined, whole.bgra());
}

#[test]
fn the_view_redraws_only_what_changed_and_stays_equal_to_the_export() {
    let base = noise(300, 200, 5);
    let mut d = busy_document(&base);
    let mut view = View::default();
    let mut cache = text();
    let mut update = |d: &Document, draft: Option<&Annotation>| {
        let scene = Scene {
            base: &base,
            document: d,
            draft,
        };
        let changed = view.update(scene, d.crop(), &mut cache).expect("update");
        let wanted = render(scene, d.crop(), &mut cache).expect("render");
        assert_eq!(view.picture(), Some(&wanted));
        changed
    };
    assert_eq!(update(&d, None), Some(d.picture()));
    assert_eq!(update(&d, None), None);

    let ids: Vec<ShapeId> = d.annotations().iter().map(|a| a.id).collect();
    let line = Shape::Line {
        from: p(250, 10),
        to: p(280, 12),
    };
    let added = add(&mut d, line);
    let changed = update(&d, None).expect("changed");
    assert!(changed.width < 50 && changed.height < 20, "{changed:?}");

    d.move_by(added, -100, 50);
    update(&d, None);
    // Restacking, renumbering, removing a hide, undo.
    d.reorder(ids[1], 8);
    update(&d, None);
    add(&mut d, Shape::Number { at: p(270, 30) });
    d.remove(ids[6]);
    update(&d, None);
    d.remove(ids[0]);
    update(&d, None);
    while d.undo() {
        update(&d, None);
    }
    while d.redo() {
        update(&d, None);
    }
    // A shape being dragged, then dropped without a change.
    let moved = d.get(ids[2]).expect("box").shape.translated(30, -20);
    let draft = d
        .draft(Some(ids[2]), moved, Style::default())
        .expect("draft");
    update(&d, Some(&draft));
    let hide = Shape::Hide {
        area: r(1, 1, 60, 60),
        style: HideStyle::Pixelate { cell: 12 },
    };
    let fresh = d.draft(None, hide, Style::default()).expect("draft");
    update(&d, Some(&fresh));
    update(&d, None);
    d.set_crop(r(10, 10, 200, 150));
    update(&d, None);
}

#[test]
fn long_strokes_dragged_over_a_large_picture_leave_no_trace() {
    let base = noise(900, 700, 11);
    let mut d = document(&base);
    add(
        &mut d,
        Shape::Hide {
            area: r(300, 200, 600, 500),
            style: HideStyle::Pixelate { cell: 40 },
        },
    );
    let shapes = [
        Shape::Arrow {
            from: p(10, 690),
            to: p(880, 15),
        },
        Shape::Box(r(50, 40, 800, 650)),
        Shape::Pen([p(5, 5), p(700, 90), p(40, 400), p(890, 690)].into()),
    ];
    let ids: Vec<ShapeId> = shapes.into_iter().map(|s| add(&mut d, s)).collect();
    let mut view = View::default();
    let mut cache = text();
    for step in 0..12 {
        if step > 0 {
            let width = [Width::Thin, Width::Thick][step % 2];
            let style = Style {
                width,
                ..Style::default()
            };
            d.restyle(ids[(step / 3) % 3], style);
            d.move_by(ids[step % 3], 7 - step as i32, step as i32 - 5);
        }
        let scene = Scene {
            base: &base,
            document: &d,
            draft: None,
        };
        view.update(scene, d.crop(), &mut cache).expect("update");
        let wanted = render(scene, d.crop(), &mut cache).expect("render");
        assert_eq!(view.picture(), Some(&wanted), "step {step}");
    }
}

#[test]
fn a_picture_of_another_size_is_refused() {
    let d = Document::new(10, 10, 100).expect("document");
    let base = filled(9, 10, WHITE);
    assert_eq!(export(&base, &d, &mut text()), Err(RenderError::Base));
}

struct Broken;

impl TextRaster for Broken {
    fn rasterise(&mut self, _: &str, _: u32) -> Option<TextMask> {
        None
    }
}

#[test]
fn text_that_cannot_be_drawn_fails_the_export_instead_of_vanishing() {
    let base = filled(30, 30, WHITE);
    let mut d = document(&base);
    add(&mut d, Shape::Number { at: p(10, 10) });
    let mut broken = TextCache::new(Box::new(Broken));
    assert_eq!(export(&base, &d, &mut broken), Err(RenderError::Text));
}
