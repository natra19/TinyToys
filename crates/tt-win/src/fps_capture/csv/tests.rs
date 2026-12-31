use std::io::BufReader;
use std::time::Duration;

use super::{Columns, Lines, MAX_LINE};
use crate::fps_capture::Frame;

/// The header 2.6.1 writes with our flags (from `CsvOutput.cpp`).
const HEADER: &str = "Application,ProcessID,SwapChainAddress,PresentRuntime,SyncInterval,\
    PresentFlags,AllowsTearing,PresentMode,TimeInSeconds,MsBetweenSimulationStart,\
    MsBetweenPresents,MsBetweenDisplayChange";
const ROW: &str = "a.exe,42,0x1,DXGI,0,512,1,Hardware: Independent Flip,1.5,NA,10.25,NA";

fn frame() -> Frame {
    Frame {
        at: Duration::from_millis(1500),
        interval_ms: 10.25,
        swap_chain: 1,
    }
}

fn columns(header: &str) -> Columns {
    Columns::from_header(header).expect("header")
}

#[test]
fn reads_a_row_of_the_pinned_columns() {
    assert_eq!(columns(HEADER).frame(ROW), Some(frame()));
}

#[test]
fn reads_the_swap_chain_as_hexadecimal() {
    let row = ROW.replacen(",0x1,", ",0x1C2A9F0,", 1);
    let read = columns(HEADER).frame(&row).expect("frame");
    assert_eq!(read.swap_chain, 0x01C2_A9F0);
}

#[test]
fn finds_columns_by_name_in_any_order() {
    let columns = columns("\u{feff}msbetweenpresents,Application,TimeInSeconds,Extra");
    let unnamed = Frame {
        swap_chain: 0,
        ..frame()
    };
    assert_eq!(columns.frame("10.25,a.exe,1.5,x"), Some(unnamed));
}

#[test]
fn other_lines_are_not_a_header() {
    assert!(Columns::from_header("warning: something").is_none());
    assert!(Columns::from_header("Application,TimeInSeconds").is_none());
}

#[test]
fn a_comma_in_the_program_name_does_not_shift_the_values() {
    let row = ROW.replacen("a.exe", "a,b.exe", 1);
    assert_eq!(columns(HEADER).frame(&row), Some(frame()));
}

#[test]
fn unusable_values_and_short_rows_are_dropped() {
    let columns = columns(HEADER);
    for bad in ["NA", "", "abc", "inf", "NaN", "0", "-3"] {
        let row = ROW.replace("10.25", bad);
        assert_eq!(columns.frame(&row), None, "interval {bad:?}");
    }
    assert_eq!(columns.frame(&ROW.replace("1.5", "NA")), None);
    assert_eq!(columns.frame(&ROW.replace("1.5", "1e300")), None);
    assert_eq!(columns.frame("a.exe,42,0x1,DXGI,0,512"), None);
    assert_eq!(columns.frame(""), None);
}

fn lines(bytes: &[u8]) -> Vec<String> {
    // a tiny buffer, so that lines arrive in pieces
    let mut lines = Lines::new(BufReader::with_capacity(7, bytes));
    std::iter::from_fn(|| lines.next_line()).collect()
}

#[test]
fn a_line_without_its_newline_is_dropped() {
    assert_eq!(lines(b"one\r\ntwo\nthr"), ["one", "two"]);
}

#[test]
fn an_over_long_line_is_dropped_and_the_next_one_read() {
    let mut bytes = vec![b'x'; MAX_LINE + 1];
    bytes.extend_from_slice(b"\nok\n");
    bytes.extend(vec![b'y'; MAX_LINE]);
    bytes.push(b'\n');
    let read = lines(&bytes);
    assert_eq!(read.len(), 2);
    assert_eq!(read[0], "ok");
    assert_eq!(read[1].len(), MAX_LINE);
}

#[test]
fn invalid_text_does_not_end_the_stream() {
    let mut bytes = b"\xff\xfe.exe,42,0x1,DXGI,0,512,1,x,1.5,NA,10.25,NA\n".to_vec();
    bytes.extend_from_slice(b"\x80\x81\nlast\n");
    let read = lines(&bytes);
    assert_eq!(read.len(), 3);
    assert_eq!(columns(HEADER).frame(&read[0]), Some(frame()));
    assert_eq!(columns(HEADER).frame(&read[1]), None);
    assert_eq!(read[2], "last");
}
