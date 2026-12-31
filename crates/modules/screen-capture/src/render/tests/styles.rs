use super::*;
use tt_core::capture::document::{Edge, Variant};

#[test]
fn solid_is_opaque_even_under_overlapping_filters_in_either_order() {
    let secret = r(12, 9, 39, 29);
    for filter in [
        HideStyle::Blur { sigma: 16 },
        HideStyle::Pixelate { cell: 12 },
    ] {
        for reverse in [false, true] {
            let output = |value: u8| {
                let mut base = filled(60, 40, WHITE);
                for y in 9..29 {
                    for x in 12..39 {
                        let i = (y * 60 + x) * 4;
                        base.bgra_mut()[i..i + 4].copy_from_slice(&[value, 0, 0, value]);
                    }
                }
                let mut doc = document(&base);
                let mut masks = [
                    Shape::Hide {
                        area: secret,
                        style: HideStyle::Solid,
                    },
                    Shape::Hide {
                        area: r(0, 0, 60, 40),
                        style: filter,
                    },
                ];
                if reverse {
                    masks.reverse();
                }
                for shape in masks {
                    add(&mut doc, shape);
                }
                let out = flat(&base, &doc);
                let mut bands = Vec::new();
                export_bands(&base, &doc, &mut text(), 3, |b| {
                    bands.extend_from_slice(b.bgra())
                })
                .expect("bands");
                assert_eq!(out.bgra(), bands);
                assert!(bands.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
                bands
            };
            assert_eq!(output(0), output(255));
        }
    }
}

#[test]
fn blur_flattens_transparent_rgb_and_changes_fine_detail() {
    let mut base = noise(70, 50, 88);
    base.bgra_mut()[0..4].copy_from_slice(&[255, 199, 222, 0]);
    let mut doc = document(&base);
    add(
        &mut doc,
        Shape::Hide {
            area: r(0, 0, 70, 50),
            style: HideStyle::Blur { sigma: 16 },
        },
    );
    let out = flat(&base, &doc);
    base.bgra_mut()[..4].fill(0);
    assert_eq!(flat(&base, &doc).bgra(), out.bgra());
    assert_ne!(at(&out, 30, 20), at(&base, 30, 20));
    assert!(out.bgra().as_chunks::<4>().0.iter().all(|p| p[3] == 255));
}

#[test]
fn styles_crossing_tiles_are_identical_in_bands() {
    let base = noise(620, 130, 18);
    let mut doc = document(&base);
    for (i, variant) in [
        Variant::Curve,
        Variant::Sketch,
        Variant::Dashed,
        Variant::Taper,
        Variant::Both,
    ]
    .into_iter()
    .enumerate()
    {
        let y = i as i32 * 19 + 26;
        doc.add(
            Shape::Arrow {
                from: p(389, y),
                to: p(590, y + 15),
            },
            Style {
                variant,
                edge: Edge::On,
                ..Style::default()
            },
        )
        .expect("arrow");
    }
    doc.add(
        Shape::Ellipse(r(460, 9, 583, 98)),
        Style {
            variant: Variant::Sketch,
            ..Style::default()
        },
    )
    .expect("ellipse");
    let full = flat(&base, &doc);
    let mut bands = Vec::new();
    export_bands(&base, &doc, &mut text(), 17, |b| {
        bands.extend_from_slice(b.bgra())
    })
    .expect("bands");
    assert_eq!(full.bgra(), bands);
}

#[test]
fn a_hide_wholly_under_other_hides_stays_opaque() {
    let base = noise(120, 80, 5);
    let mut doc = document(&base);
    for _ in 0..2 {
        add(
            &mut doc,
            Shape::Hide {
                area: r(10, 10, 60, 50),
                style: HideStyle::Pixelate { cell: 16 },
            },
        );
    }
    assert!(
        flat(&base, &doc)
            .bgra()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[3] == 255)
    );
}

#[test]
fn a_blurred_area_is_never_a_sliver() {
    let base = noise(120, 80, 6);
    let mut doc = document(&base);
    add(
        &mut doc,
        Shape::Hide {
            area: r(10, 10, 13, 12),
            style: HideStyle::Blur { sigma: 16 },
        },
    );
    let Shape::Hide { area, .. } = doc.annotations()[0].shape else {
        unreachable!("a hide was added")
    };
    assert!(area.width >= 32 && area.height >= 32, "{area:?}");
}

#[test]
fn a_bent_arrow_is_whole_in_bands() {
    let base = noise(900, 900, 4);
    let mut doc = document(&base);
    for bend in [-75, 75] {
        doc.add(
            Shape::Arrow {
                from: p(250, 250),
                to: p(750, 750),
            },
            Style {
                variant: Variant::Curve,
                bend,
                ..Style::default()
            },
        )
        .expect("arrow");
    }
    let full = flat(&base, &doc);
    let mut bands = Vec::new();
    export_bands(&base, &doc, &mut text(), 16, |b| {
        bands.extend_from_slice(b.bgra())
    })
    .expect("bands");
    assert_eq!(full.bgra(), bands);
}

/// Every style on a light, a dark and a busy ground, to be looked at. Writes only with
/// `TT_SHOTS` set.
#[test]
fn a_sheet_of_every_style() {
    let Some(folder) = std::env::var_os("TT_SHOTS") else {
        return;
    };
    let folder = std::path::Path::new(&folder);
    std::fs::create_dir_all(folder).expect("folder");
    let (w, h) = (900u32, 640u32);
    let busy = noise(w, h, 3);
    for (name, base) in [
        ("light", filled(w, h, [250, 250, 250, 255])),
        ("dark", filled(w, h, [34, 30, 28, 255])),
        ("busy", busy),
    ] {
        let mut doc = document(&base);
        let mut put = |shape: Shape, style: Style| {
            doc.add(shape, style).expect("shape");
        };
        let style = |variant, colour| Style {
            variant,
            colour,
            ..Style::default()
        };
        use Variant::*;
        for (i, v) in [Plain, Taper, Both, Curve, Dashed, Sketch]
            .into_iter()
            .enumerate()
        {
            let y = 20 + 40 * i as i32;
            let (from, to) = (p(20, y + 20), p(200, y));
            put(Shape::Arrow { from, to }, style(v, Colour::Red));
        }
        for (i, v) in [Plain, Rounded, Tint, Dashed, Sketch]
            .into_iter()
            .enumerate()
        {
            let x = 230 + 130 * i as i32;
            put(
                Shape::Box(r(x.into(), 20, (x + 110).into(), 90)),
                style(v, Colour::Blue),
            );
        }
        for (i, v) in [Plain, Tint, Dashed, Sketch].into_iter().enumerate() {
            let x = 230 + 130 * i as i32;
            put(
                Shape::Ellipse(r(x.into(), 110, (x + 110).into(), 180)),
                style(v, Colour::Green),
            );
        }
        for (i, v) in [Plain, Dashed, Marker, Sketch].into_iter().enumerate() {
            let y = 210 + 20 * i as i32;
            let (from, to) = (p(230, y), p(500, y));
            put(Shape::Line { from, to }, style(v, Colour::Violet));
        }
        let colours = [
            Colour::Red,
            Colour::Orange,
            Colour::Yellow,
            Colour::Green,
            Colour::Blue,
            Colour::Black,
            Colour::Lime,
            Colour::Cyan,
            Colour::Violet,
            Colour::Pink,
            Colour::White,
        ];
        for (i, colour) in colours.into_iter().enumerate() {
            let x = 20 + 78 * i as i32;
            let (from, to) = (p(x, 340), p(x + 60, 300));
            put(Shape::Arrow { from, to }, style(Plain, colour));
            put(
                Shape::Box(r(x.into(), 355, (x + 60).into(), 385)),
                style(Plain, colour),
            );
            put(
                Shape::Highlight(r(x.into(), 400, (x + 60).into(), 425)),
                style(Plain, colour),
            );
        }
        for (i, v) in [Plain, Plate, Outline, Hand].into_iter().enumerate() {
            let at = p(20 + 210 * i as i32, 450);
            let text = "Text".to_owned();
            put(Shape::Text { at, text }, style(v, Colour::Red));
        }
        for (i, hide) in [
            HideStyle::Solid,
            HideStyle::Pixelate { cell: 16 },
            HideStyle::Blur { sigma: 16 },
        ]
        .into_iter()
        .enumerate()
        {
            let x = 20 + 210 * i as i32;
            let area = r(x.into(), 540, (x + 180).into(), 610);
            put(Shape::Hide { area, style: hide }, Style::default());
        }
        let mut text = TextCache::new(Box::new(tt_win::text_raster::GdiText));
        let out = export(&base, &doc, &mut text).expect("export");
        let file = std::fs::File::create(folder.join(format!("sheet-{name}.png"))).expect("file");
        let mut encoder = png::Encoder::new(file, w, h);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let rgb: Vec<u8> = out
            .bgra()
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[2], p[1], p[0]])
            .collect();
        let mut writer = encoder.write_header().expect("header");
        writer.write_image_data(&rgb).expect("pixels");
    }
}

#[test]
fn a_dashed_line_has_gaps() {
    let base = filled(120, 20, WHITE);
    let mut doc = document(&base);
    let style = Style {
        variant: Variant::Dashed,
        ..Style::default()
    };
    doc.add(
        Shape::Line {
            from: p(5, 10),
            to: p(110, 10),
        },
        style,
    )
    .expect("line");
    let out = flat(&base, &doc);
    let inked = (10..100).filter(|&x| at(&out, x, 10) != WHITE).count();
    assert!((30..80).contains(&inked), "{inked}");
}
