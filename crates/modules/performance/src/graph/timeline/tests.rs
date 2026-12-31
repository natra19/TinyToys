use slint::Rgb8Pixel;

use super::*;

const fn grey(v: u8) -> Rgb8Pixel {
    Rgb8Pixel { r: v, g: v, b: v }
}

const STYLE: Style = Style {
    background: grey(255),
    ground: grey(230),
    around: grey(10),
    area: grey(200),
    line: grey(100),
    ink: grey(0),
};

fn column(pixels: &[Rgb8Pixel], width: usize, x: usize) -> Vec<Rgb8Pixel> {
    pixels.chunks(width).map(|row| row[x]).collect()
}

#[test]
fn a_column_without_a_value_stays_bare() {
    let values = [Some(0.5), Some(0.5), None, None, None, Some(0.5), Some(0.5)];
    let trace = Trace {
        average: &values,
        highest: &values,
        dashed: None,
    };
    let drawn = plot(&trace, 7, 40, 1.0, STYLE).expect("drawn");
    let gap = column(drawn.as_slice(), 7, 3);
    // away from the rounded corners
    assert!(gap[6..34].iter().all(|p| *p == STYLE.background), "{gap:?}");
}

#[test]
fn a_value_of_zero_keeps_its_line() {
    let values = [Some(0.0); 20];
    let trace = Trace {
        average: &values,
        highest: &values,
        dashed: None,
    };
    let drawn = plot(&trace, 20, 40, 1.0, STYLE).expect("drawn");
    let middle = column(drawn.as_slice(), 20, 10);
    // antialiased, so darker than the area rather than exactly the line colour
    assert!(
        middle[37..].iter().any(|p| p.r < STYLE.area.r),
        "{middle:?}"
    );
}

#[test]
fn no_size_no_picture() {
    let trace = Trace {
        average: &[],
        highest: &[],
        dashed: None,
    };
    assert!(plot(&trace, 0, 40, 1.0, STYLE).is_none());
    assert!(marks(&[], 10, 0, STYLE.ink).is_none());
}

#[test]
fn a_mark_at_the_edge_is_not_cut() {
    let drawn = marks(&[(0.0, Shape::Diamond)], 40, 10, STYLE.ink).expect("drawn");
    let opaque = drawn.as_slice().iter().filter(|p| p.a == 255).count();
    let centred = marks(&[(20.0, Shape::Diamond)], 40, 10, STYLE.ink).expect("drawn");
    let whole = centred.as_slice().iter().filter(|p| p.a == 255).count();
    assert_eq!(opaque, whole);
}
