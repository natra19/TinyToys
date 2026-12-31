use super::*;

const SERIAL: &[u8] = b"SENTINEL-SN\n ";

fn sample() -> Vec<u8> {
    let mut raw = vec![0u8; BLOCK];
    raw[..8].copy_from_slice(&MAGIC);
    raw[12..16].copy_from_slice(b"SNTL");
    (raw[21], raw[22]) = (60, 34);
    // A preferred timing of 597 x 336 mm.
    raw[54..56].copy_from_slice(&[1, 1]);
    (raw[66], raw[67], raw[68]) = (0x55, 0x50, 0x21);
    raw[72 + 3] = 0xFF;
    raw[72 + 5..72 + 18].copy_from_slice(SERIAL);
    raw[90 + 3] = NAME_TAG;
    raw[90 + 5..90 + 18].copy_from_slice(b"Model X27\n   ");
    raw
}

#[test]
fn reads_name_and_size_without_the_serial() {
    let edid = parse(&sample()).expect("a valid block");
    assert_eq!(edid.name.as_deref(), Some("Model X27"));
    assert_eq!(edid.size_inches, Some(27.0));
    let text = format!("{edid:?}");
    assert!(
        !text.contains("SENTINEL") && !text.contains("SNTL"),
        "{text}"
    );
}

#[test]
fn an_aspect_ratio_in_the_timing_gives_way_to_the_centimetres() {
    let mut raw = sample();
    (raw[66], raw[67], raw[68]) = (16, 9, 0);
    let inches = parse(&raw).and_then(|e| e.size_inches);
    assert_eq!(inches, Some(27.2));
}

#[test]
fn every_truncation_is_refused() {
    let whole = sample();
    for length in 0..whole.len() {
        assert_eq!(parse(&whole[..length]), None);
    }
}

#[test]
fn every_corrupted_byte_is_survived() {
    let whole = sample();
    for at in 0..whole.len() {
        for value in [0, 0x0A, 0x7F, 0xFC, 0xFF] {
            let mut bad = whole.clone();
            bad[at] = value;
            let _ = parse(&bad);
        }
    }
}
