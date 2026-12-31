use super::*;

fn sample() -> Pixels {
    let bgra = (0u8..6).flat_map(|i| [i * 40, 10, 200, 255]).collect();
    Pixels {
        width: 3,
        height: 2,
        bgra,
    }
}

#[test]
fn png_and_dib_round_trip_keeps_pixels() {
    let png = encode_png(&sample()).expect("encode");
    assert!(png.starts_with(b"\x89PNG"));
    let dib = to_dib(&png).expect("to dib");
    let back = decode(&dib_as_bmp(&dib).expect("bmp")).expect("decode");
    assert_eq!((back.width, back.height), (3, 2));
    // A 32-bit BI_RGB DIB has no alpha channel; compare colours only.
    for (a, b) in back
        .bgra
        .as_chunks::<4>()
        .0
        .iter()
        .zip(sample().bgra.as_chunks::<4>().0)
    {
        assert_eq!(a[..3], b[..3]);
    }
}

#[test]
fn rejects_garbage() {
    assert!(dib_to_png(&[1, 2, 3]).is_err());
    assert!(dib_to_png(&[0xFF; 64]).is_err());
    assert!(to_png(b"not an image").is_err());
}
