use super::*;

const SERIAL: &str = "SENTINEL-SN-0001";
const ASSET: &str = "SENTINEL-ASSET";

fn structure(kind: u8, handle: u16, fields: &[(usize, &[u8])], strings: &[&str]) -> Vec<u8> {
    let length = fields
        .iter()
        .map(|&(at, b)| at + b.len())
        .max()
        .unwrap_or(4);
    let mut out = vec![0u8; length];
    out[0] = kind;
    out[1] = length as u8;
    out[2..4].copy_from_slice(&handle.to_le_bytes());
    for &(at, bytes) in fields {
        out[at..at + bytes.len()].copy_from_slice(bytes);
    }
    for text in strings {
        out.extend_from_slice(text.as_bytes());
        out.push(0);
    }
    if strings.is_empty() {
        out.push(0);
    }
    out.push(0);
    out
}

fn raw(structures: &[Vec<u8>]) -> Vec<u8> {
    let table = structures.concat();
    let mut out = vec![0, 3, 3, 0];
    out.extend_from_slice(&(table.len() as u32).to_le_bytes());
    out.extend_from_slice(&table);
    out
}

fn array(slots: u16) -> Vec<u8> {
    structure(ARRAY, 0x40, &[(5, &[3]), (0x0D, &slots.to_le_bytes())], &[])
}

fn device(size: u16, extended: u32) -> Vec<u8> {
    structure(
        DEVICE,
        0x41,
        &[
            (0x04, &0x40u16.to_le_bytes()),
            (0x0C, &size.to_le_bytes()),
            (0x12, &[0x22]),
            (0x15, &5600u16.to_le_bytes()),
            (0x17, &[1]),
            (0x18, &[2]),
            (0x19, &[3]),
            (0x1C, &extended.to_le_bytes()),
            (0x20, &4800u16.to_le_bytes()),
        ],
        &["Maker  ", SERIAL, ASSET],
    )
}

fn sample() -> Vec<u8> {
    raw(&[
        array(4),
        device(8192, 0),
        device(0x7FFF, 65536),
        device(0, 0),
    ])
}

#[test]
fn reads_filled_and_free_slots() {
    let slots = slots(&sample()).expect("a table with slots");
    assert_eq!(slots.free, 2);
    let sizes: Vec<_> = slots.filled.iter().map(|s| s.size).collect();
    assert_eq!(sizes, [Ok(8192 * MIB), Ok(65536 * MIB)]);
    let first = &slots.filled[0];
    assert_eq!(first.kind, Ok("DDR5".into()));
    assert_eq!(first.speed_mts, Ok(4800));
    assert_eq!(first.maker, Ok("Maker".into()));
    assert_eq!(first.rated_mts, Ok(5600));
}

#[test]
fn serials_do_not_come_out() {
    let slots = slots(&sample()).expect("a table with slots");
    let text = format!("{:?}", slots.filled);
    assert!(!text.contains("SENTINEL"), "{text}");
}

#[test]
fn every_truncation_is_survived() {
    let whole = sample();
    for length in 0..whole.len() {
        if let Some(found) = slots(&whole[..length]) {
            assert!(!format!("{:?}", found.filled).contains("SENTINEL"));
        }
    }
}

#[test]
fn every_corrupted_byte_is_survived() {
    let whole = sample();
    for at in 0..whole.len() {
        for value in [0, 1, 3, 4, 17, 127, 255] {
            let mut bad = whole.clone();
            bad[at] = value;
            let _ = slots(&bad);
        }
    }
}

#[test]
fn hostile_structures_end_the_walk() {
    assert!(slots(&[]).is_none());
    assert!(slots(&raw(&[vec![17, 0, 0, 0, 0, 0]])).is_none());
    // No terminator after the strings.
    assert!(slots(&raw(&[vec![17, 4, 0, 0, b'a']])).is_none());
}

#[test]
fn a_string_number_past_the_end_is_missing() {
    let record = structure(DEVICE, 1, &[(0x0C, &[0, 16]), (0x17, &[9])], &["a"]);
    let found = slots(&raw(&[record])).expect("one slot");
    assert_eq!(found.filled[0].maker, Err(Unavailable::NotReported));
    assert_eq!(found.filled[0].speed_mts, Err(Unavailable::NotReported));
}

#[test]
fn part_number_and_form_factor_are_read() {
    let record = structure(
        DEVICE,
        1,
        &[(0x0C, &[0, 16]), (0x0E, &[0x0D]), (0x1A, &[1])],
        &["PART-1"],
    );
    let found = slots(&raw(&[record])).expect("one slot");
    assert_eq!(found.filled[0].part_number, Ok("PART-1".into()));
    assert_eq!(found.filled[0].form_factor, Ok("SODIMM".into()));
}

#[test]
fn placeholders_of_board_makers_count_as_missing() {
    assert!(meaningful("System Product Name").is_err());
}
