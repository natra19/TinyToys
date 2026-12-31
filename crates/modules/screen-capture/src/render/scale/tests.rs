use super::*;

fn run(source: &[u8], from: (u32, u32), to: (u32, u32)) -> Vec<u8> {
    let mut resizer = Resizer::new(from, to).expect("a size");
    let mut out = Vec::new();
    for row in source.chunks_exact(from.0 as usize * 4) {
        resizer.push(row, &mut |line| out.extend_from_slice(line));
    }
    assert_eq!(
        out.len(),
        to.0 as usize * to.1 as usize * 4,
        "{from:?} to {to:?}"
    );
    out
}

#[test]
fn every_output_row_comes_out_and_a_flat_colour_stays_it() {
    let source = [10, 200, 30, 255].repeat(70);
    for to in [(1, 1), (3, 2), (10, 7), (7, 10), (33, 1), (1, 33), (41, 29)] {
        let out = run(&source, (10, 7), to);
        assert!(
            out.as_chunks::<4>()
                .0
                .iter()
                .all(|&p| p == [10, 200, 30, 255]),
            "{to:?}"
        );
    }
}

#[test]
fn shrinking_averages_the_area() {
    // black and white columns, halved
    let source: Vec<u8> = (0..16)
        .flat_map(|i| {
            let v = if i % 2 == 0 { 0 } else { 255 };
            [v, v, v, 255]
        })
        .collect();
    let out = run(&source, (4, 4), (2, 2));
    assert!(
        out.as_chunks::<4>()
            .0
            .iter()
            .all(|&p| p == [128, 128, 128, 255])
    );
    // a pixel and a half each
    let ramp: Vec<u8> = [0, 90, 180].iter().flat_map(|&v| [v, v, v, 255]).collect();
    let out = run(&ramp, (3, 1), (2, 1));
    assert_eq!((out[0], out[4]), (30, 150));
}

#[test]
fn transparent_pixels_lend_no_colour() {
    let source = [[255, 255, 255, 0], [0, 0, 200, 255]].concat();
    assert_eq!(run(&source, (2, 1), (1, 1)), [0, 0, 200, 128]);
    let out = run(&source, (2, 1), (8, 1));
    for p in out.as_chunks::<4>().0.iter().filter(|p| p[3] > 0) {
        assert_eq!(p[..3], [0, 0, 200], "{p:?}");
    }
}

#[test]
fn the_same_size_is_the_same_picture() {
    let source: Vec<u8> = (0..6 * 5)
        .flat_map(|i| [i as u8 * 7, i as u8 * 3, 255 - i as u8, 255])
        .collect();
    assert_eq!(run(&source, (6, 5), (6, 5)), source);
}
