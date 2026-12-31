use super::resize_rgba;

#[test]
fn same_size_returns_exact_copy() {
    let src = vec![10, 20, 30, 255, 40, 50, 60, 128, 0, 0, 0, 0, 255, 0, 0, 255];
    assert_eq!(resize_rgba(&src, (2, 2), (2, 2)), Some(src));
}

#[test]
fn rejects_empty_or_mismatched_buffer() {
    assert_eq!(resize_rgba(&[], (0, 10), (5, 5)), None);
    assert_eq!(resize_rgba(&[0; 16], (2, 2), (0, 2)), None);
    assert_eq!(resize_rgba(&[0; 12], (2, 2), (1, 1)), None);
}

#[test]
fn premultiplied_downscale_keeps_transparent_rgb_out_of_edges() {
    // Left half opaque white, right half fully transparent black (0,0,0,0).
    // Straight-alpha resampling would bleed dark grey into the anti-aliased edge;
    // premultiplied resampling must keep every non-zero pixel pure white (255, 255, 255).
    let (w, h) = (64, 64);
    let mut src = vec![0_u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w / 2 {
            let at = ((y * w + x) * 4) as usize;
            src[at..at + 4].copy_from_slice(&[255, 255, 255, 255]);
        }
    }
    let out = resize_rgba(&src, (w, h), (15, 15)).expect("resized");
    let mut saw_edge = false;
    for px in out.as_chunks::<4>().0 {
        if px[3] > 0 {
            assert_eq!(&px[..3], &[255, 255, 255], "dark halo on edge: {px:?}");
            if px[3] < 255 {
                saw_edge = true;
            }
        }
    }
    assert!(saw_edge, "expected smooth semi-transparent edge pixel");
}

#[test]
fn downscale_smooths_diagonal_line_without_jagged_binary_steps() {
    let (w, h) = (128_u32, 128_u32);
    let mut src = vec![0_u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            if x.abs_diff(y) <= 4 {
                let at = ((y * w + x) * 4) as usize;
                src[at..at + 4].copy_from_slice(&[40, 120, 220, 255]);
            }
        }
    }
    let out = resize_rgba(&src, (w, h), (40, 40)).expect("resized");
    let semi = out
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[3] > 0 && px[3] < 255)
        .count();
    assert!(semi > 20, "expected anti-aliased diagonal pixels: {semi}");
}

#[test]
fn upscale_preserves_solid_colour() {
    let src = [20_u8, 80, 160, 255].repeat(16);
    let out = resize_rgba(&src, (4, 4), (10, 10)).expect("resized");
    assert!(
        out.as_chunks::<4>()
            .0
            .iter()
            .all(|px| *px == [20, 80, 160, 255])
    );
}
