use super::*;
use crate::record::fixtures::{DAY_START_MS, process, record};

fn encode(records: &[Record]) -> Vec<u8> {
    let mut names = NameTable::default();
    let mut bytes = header().to_vec();
    for record in records {
        encode_record(&mut bytes, record, &mut names);
    }
    bytes
}

fn full() -> Record {
    Record {
        time_ms: DAY_START_MS + 123,
        totals: Totals {
            cpu_percent: Some(97.25),
            memory_used_mb: Some(14_438),
            memory_total_mb: Some(16_076),
            disk_active_percent: Some(100.0),
            disk_read_bytes_per_s: Some(7_000_000_000),
            disk_write_bytes_per_s: Some(0),
            receive_bytes_per_s: Some(u64::MAX),
            send_bytes_per_s: Some(127),
            gpu_percent: Some(0.5),
        },
        processes: vec![
            process("chrome.exe", 40.5, 3_000),
            ProcessUse {
                name: "Bộ gõ.exe".into(),
                cpu_percent: None,
                memory_mb: None,
                count: 70_000,
            },
        ],
    }
}

#[test]
fn records_round_trip_and_names_are_written_once() {
    let empty = Record {
        time_ms: DAY_START_MS + 10_123,
        totals: Totals::default(),
        processes: Vec::new(),
    };
    let records = vec![full(), empty, full()];
    let bytes = encode(&records);

    let scan = scan(&bytes);

    assert_eq!(scan.records, records);
    assert_eq!((scan.end, scan.good_len), (End::Clean, bytes.len()));
    let written = bytes.windows(10).filter(|w| w == b"chrome.exe").count();
    assert_eq!(written, 1);
}

#[test]
fn a_missing_value_stays_missing_and_is_not_zero() {
    let mut zero = record(DAY_START_MS, 0.0);
    zero.totals.gpu_percent = Some(f32::NAN);

    let read = scan(&encode(&[zero])).records.remove(0);

    assert_eq!(read.totals.cpu_percent, Some(0.0));
    assert_eq!(read.totals.gpu_percent, None);
    assert_eq!(read.totals.disk_read_bytes_per_s, None);
}

/// The record types have no field for a command line or a title; the one string they have is
/// the name, which is cut to its last path component.
#[test]
fn no_path_reaches_the_bytes() {
    let mut sentinel = record(DAY_START_MS, 1.0);
    sentinel.processes = vec![process(
        r"C:\Users\SENTINEL-USER/SENTINEL-DIR\tool.exe",
        1.0,
        1,
    )];

    let bytes = encode(&[sentinel]);

    assert!(!bytes.windows(8).any(|w| w == b"SENTINEL"));
    assert_eq!(&*scan(&bytes).records[0].processes[0].name, "tool.exe");
}

#[test]
fn other_versions_and_other_files_are_foreign() {
    let mut newer = encode(&[full()]);
    newer[4] = 2;
    for bytes in [newer.as_slice(), b"not a history file", b"PK"] {
        let scan = scan(bytes);
        assert_eq!((scan.end, scan.good_len), (End::Foreign, 0));
        assert!(scan.records.is_empty());
    }
}

#[test]
fn a_file_cut_short_or_left_zeroed_is_torn() {
    let header = header();
    for bytes in [&header[..3], &[0; 4096][..]] {
        let scan = scan(bytes);
        assert_eq!((scan.end, scan.good_len), (End::Torn, 0));
    }
    let mut bytes = encode(&[full()]);
    let good = bytes.len();
    bytes.extend_from_slice(&[0; 100]);
    let scan = scan(&bytes);
    assert_eq!((scan.end, scan.good_len), (End::Torn, good));
}

/// A frame whose CRC is right but whose content is not must be refused, not trusted.
#[test]
fn damaged_content_with_a_right_checksum_is_refused() {
    let good = encode(&[full()]);
    let unknown_name = {
        let mut payload = vec![TAG_RECORD];
        payload.extend_from_slice(&DAY_START_MS.to_le_bytes());
        payload.extend_from_slice(&[0, 0, 1, 9, 0, 1]);
        payload
    };
    let endless_number = [&[TAG_RECORD][..], &[0xff; 40]].concat();
    let path_name = [&[TAG_NAME][..], br"a\b.exe"].concat();
    for payload in [unknown_name, endless_number, path_name, vec![9]] {
        let mut bytes = good.clone();
        push_frame(&mut bytes, &payload);
        let scan = scan(&bytes);
        assert_eq!((scan.end, scan.good_len), (End::Corrupt, good.len()));
        assert_eq!(scan.records.len(), 1);
    }
}

#[test]
fn a_huge_length_is_refused_without_reading_it() {
    let mut bytes = encode(&[full()]);
    let good = bytes.len();
    bytes.extend_from_slice(&u32::MAX.to_le_bytes());
    bytes.extend_from_slice(&[1; 12]);

    let scan = scan(&bytes);

    assert_eq!((scan.end, scan.good_len), (End::Corrupt, good));
}

/// A small generator with a fixed seed, so that a failure can be repeated.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }
}

#[test]
fn cut_and_flipped_bytes_keep_a_good_prefix() {
    let records: Vec<Record> = (0..20)
        .map(|step| {
            let mut record = full();
            record.time_ms += step * 10_000;
            record.processes[0].name = format!("p{}.exe", step % 7).into();
            record
        })
        .collect();
    let bytes = encode(&records);
    let prefix = |found: &Scan| {
        assert!(found.records.len() <= records.len());
        assert_eq!(found.records[..], records[..found.records.len()]);
    };

    for length in 0..bytes.len() {
        let found = scan(&bytes[..length]);
        assert!(found.good_len <= length);
        prefix(&found);
    }
    let mut random = Random(0x5EED_2026);
    for _ in 0..4_000 {
        let mut damaged = bytes.clone();
        let at = random.below(damaged.len());
        damaged[at] ^= 1 << random.below(8);
        let found = scan(&damaged);
        // The two reserved header bytes are not checked.
        if at != 6 && at != 7 {
            assert!(found.records.len() < records.len(), "flip at {at}");
        }
        prefix(&found);
        // Cutting back gives a file that reads cleanly.
        if found.end != End::Foreign {
            assert_ne!(scan(&damaged[..found.good_len]).end, End::Corrupt);
        }
    }
    // Arbitrary bytes after a good header: no panic.
    for _ in 0..2_000 {
        let mut junk = header().to_vec();
        junk.extend((0..random.below(200)).map(|_| random.below(256) as u8));
        let _ = scan(&junk);
    }
    // Arbitrary payloads with a right checksum: no panic.
    for _ in 0..4_000 {
        let mut payload = vec![1 + random.below(2) as u8];
        payload.extend((0..random.below(80)).map(|_| random.below(256) as u8));
        let mut junk = header().to_vec();
        push_frame(&mut junk, &payload);
        let _ = scan(&junk);
    }
}
