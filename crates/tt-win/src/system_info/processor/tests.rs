use super::*;

fn core(mask: usize) -> Vec<u8> {
    let mut record = vec![0u8; MASKS + AFFINITY];
    let size = record.len() as u32;
    record[4..8].copy_from_slice(&size.to_le_bytes());
    record[GROUP_COUNT] = 1;
    record[MASKS..MASKS + size_of::<usize>()].copy_from_slice(&mask.to_le_bytes());
    record
}

#[test]
fn counts_cores_and_their_threads() {
    let records = [core(0b11), core(0b1100), core(0b1_0000)].concat();
    assert_eq!(counts(&records), Some((3, 5)));
}

#[test]
fn a_cut_buffer_never_panics() {
    let records = [core(0b11), core(0b1100)].concat();
    let whole = records.len() / 2;
    for length in 0..records.len() {
        let expected = (length == whole).then_some((1, 2));
        assert_eq!(counts(&records[..length]), expected, "at {length}");
    }
}

#[test]
fn a_zero_size_record_ends_the_walk() {
    assert_eq!(counts(&[0u8; 64]), None);
}

#[test]
fn the_identifier_becomes_a_signature() {
    let text = signature("Intel64 Family 6 Model 154 Stepping 3");
    assert_eq!(text, Ok("Family 6, model 154, stepping 3".into()));
    assert!(signature("something else").is_err());
}

fn record(level_or_class: [u8; 2], size: u32) -> Vec<u8> {
    let mut bytes = vec![0u8; 48];
    bytes[4..8].copy_from_slice(&48u32.to_le_bytes());
    bytes[8..10].copy_from_slice(&level_or_class);
    bytes[12..16].copy_from_slice(&size.to_le_bytes());
    bytes
}

#[test]
fn caches_are_added_by_level() {
    let records = [record([1, 0], 32), record([1, 0], 32), record([3, 0], 512)].concat();
    let found = caches(&records).expect("caches");
    assert_eq!((found.l1, found.l2, found.l3), (64, 0, 512));
    assert_eq!(caches(&records[..50]), None);
}

#[test]
fn only_cores_of_two_classes_are_hybrid() {
    // the class is the second byte
    let alike = [record([0, 0], 0), record([0, 0], 0)].concat();
    assert_eq!(hybrid(&alike), None);
    let mixed = [record([0, 1], 0), record([0, 0], 0), record([0, 0], 0)].concat();
    let found = hybrid(&mixed).expect("hybrid");
    assert_eq!((found.performance, found.efficiency), (1, 2));
}
