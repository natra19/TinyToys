use super::*;

/// The export with a new size, and the same gathered from bands of `rows`.
fn resized(base: &Picture, shape: Option<Shape>, size: (u32, u32), rows: u32) -> Picture {
    let mut d = Document::new(base.width(), base.height(), 100).expect("a picture");
    if let Some(shape) = shape {
        d.add(shape, Style::default()).expect("added");
    }
    d.resize(size.0, size.1).expect("a size");
    let whole = export(base, &d, &mut text()).expect("export");
    assert_eq!((whole.width(), whole.height()), size);
    let mut joined = Vec::new();
    export_bands(base, &d, &mut text(), rows, |band| {
        assert!(band.height() <= rows);
        joined.extend_from_slice(band.bgra());
    })
    .expect("bands");
    assert_eq!(joined, whole.bgra(), "bands of {rows} at {size:?}");
    whole
}

#[test]
fn a_resized_export_in_bands_equals_the_whole() {
    let base = noise(90, 700, 3);
    let shape = Shape::Arrow {
        from: p(5, 5),
        to: p(80, 650),
    };
    for size in [(45, 350), (31, 233), (135, 1050), (90, 100), (20, 900)] {
        for rows in [1, 7, 64, 1000] {
            resized(&base, Some(shape.clone()), size, rows);
        }
    }
}

#[test]
fn drawings_scale_with_the_picture() {
    let base = filled(200, 200, WHITE);
    let shape = Shape::Hide {
        area: r(40, 60, 120, 100),
        style: HideStyle::Solid,
    };
    let out = resized(&base, Some(shape), (100, 100), 16);
    let at = |x: usize, y: usize| &out.bgra()[(y * 100 + x) * 4..][..4];
    assert_eq!(at(20, 30), BLACK);
    assert_eq!(at(59, 49), BLACK);
    assert_eq!(at(19, 30), WHITE);
    assert_eq!(at(60, 49), WHITE);
}

#[test]
fn what_was_hidden_does_not_come_back_by_resizing() {
    let area = r(10, 10, 50, 40);
    let plain = filled(64, 64, WHITE);
    // the same picture but for what lies under the hidden area
    let mut secret = plain.clone();
    let under = noise(40, 30, 9);
    for y in 0..30 {
        let at = ((y + 10) * 64 + 10) * 4;
        secret.bgra_mut()[at..at + 160].copy_from_slice(&under.bgra()[y * 160..][..160]);
    }
    for style in [HideStyle::Solid, HideStyle::Pixelate { cell: 12 }] {
        for size in [(32, 32), (13, 17), (200, 150)] {
            let hide = Shape::Hide { area, style };
            let a = resized(&plain, Some(hide.clone()), size, 8);
            let b = resized(&secret, Some(hide), size, 8);
            // the mosaic may differ by the rounded mean, which the unresized export shows too
            if style == HideStyle::Solid {
                assert_eq!(a.bgra(), b.bgra(), "{size:?}");
            } else {
                let mut d = Document::new(64, 64, 100).expect("a picture");
                d.add(Shape::Hide { area, style }, Style::default());
                let flat = export(&secret, &d, &mut text()).expect("export");
                let again = resized(&flat, None, size, 8);
                assert_eq!(
                    b.bgra(),
                    again.bgra(),
                    "hidden first, then scaled: {size:?}"
                );
            }
        }
    }
}
