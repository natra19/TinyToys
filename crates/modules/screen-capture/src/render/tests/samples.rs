//! Pictures to look at: `TT_SAMPLES=<folder> cargo test -p screen-capture samples -- --ignored`

use std::path::Path;

use super::*;

fn save(picture: &Picture, path: &Path) {
    let mut rgba = picture.bgra().to_vec();
    rgba.as_chunks_mut::<4>()
        .0
        .iter_mut()
        .for_each(|p| p.swap(0, 2));
    let file = std::fs::File::create(path).expect("file");
    let mut encoder = png::Encoder::new(file, picture.width(), picture.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut w| w.write_image_data(&rgba))
        .expect("png");
}

/// White and dark halves with rows of "words".
fn page() -> Picture {
    let mut page = filled(640, 400, WHITE);
    for (i, pixel) in page
        .bgra_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let (x, y) = (i % 640, i / 640);
        if y >= 260 {
            pixel.copy_from_slice(&[46, 40, 36, 255]);
        }
        if y % 24 > 8 && y % 24 < 18 && x % 47 < 38 && (x * 7 + y / 24 * 13) % 5 < 3 {
            let ink = if y >= 260 { 215 } else { 40 };
            pixel.copy_from_slice(&[ink, ink, ink, 255]);
        }
    }
    page
}

fn shapes(d: &mut Document, width: Width, colour: Colour, top: i32) {
    let style = Style {
        colour,
        width,
        ..Style::default()
    };
    let y = |dy: i32| top + dy;
    let rect = |l: i32, t: i32, r_: i32, b: i32| r(l.into(), y(t).into(), r_.into(), y(b).into());
    let list = [
        Shape::Arrow {
            from: p(150, y(20)),
            to: p(30, y(80)),
        },
        Shape::Box(rect(170, 15, 260, 80)),
        Shape::Line {
            from: p(280, y(80)),
            to: p(350, y(20)),
        },
        Shape::Pen(
            (0..40)
                .map(|i| p(370 + i * 3, y(50 + ((i % 10) - 5).abs() * 6)))
                .collect(),
        ),
        Shape::Highlight(rect(500, 20, 620, 45)),
        Shape::Number { at: p(520, y(70)) },
        Shape::Number { at: p(560, y(70)) },
        Shape::Arrow {
            from: p(590, y(75)),
            to: p(600, y(68)),
        },
    ];
    for shape in list {
        d.add(shape, style).expect("shape");
    }
}

#[test]
#[ignore = "writes pictures to TT_SAMPLES"]
fn samples_of_every_shape() {
    let Ok(folder) = std::env::var("TT_SAMPLES") else {
        return;
    };
    let folder = Path::new(&folder);
    for scale in [100, 150] {
        let base = page();
        let mut d = Document::new(640, 400, scale).expect("document");
        shapes(&mut d, Width::Thin, Colour::Blue, 0);
        shapes(&mut d, Width::Medium, Colour::Red, 90);
        shapes(&mut d, Width::Thick, Colour::Yellow, 280);
        for (x, style) in [
            (20, HideStyle::Solid),
            (180, HideStyle::Pixelate { cell: 12 }),
            (340, HideStyle::Pixelate { cell: 24 }),
        ] {
            let area = r(x, 188, x + 140, 248);
            add(&mut d, Shape::Hide { area, style });
        }
        let note = Shape::Text {
            at: p(500, 200),
            text: "2026 12".into(),
        };
        add(&mut d, note);
        save(
            &flat(&base, &d),
            &folder.join(format!("shapes-{scale}.png")),
        );
    }
}
