use std::path::PathBuf;

use super::*;
use crate::clipboard::read::parse_drop_files;

#[test]
fn cf_html_offsets_point_at_the_fragment() {
    let block = String::from_utf8(cf_html("<b>Xin chào</b>")).expect("utf-8");
    let offset = |name: &str| {
        let line = block
            .lines()
            .find_map(|l| l.strip_prefix(name))
            .expect("header");
        line.parse::<usize>().expect("number")
    };
    assert_eq!(
        &block[offset("StartFragment:")..offset("EndFragment:")],
        "<b>Xin chào</b>"
    );
    assert_eq!(offset("EndHTML:"), block.len());
    assert!(block[offset("StartHTML:")..].starts_with("<html>"));
}

#[test]
fn file_list_round_trips_and_bad_blocks_give_nothing() {
    let paths = vec![PathBuf::from(r"C:\tạm\a.txt"), PathBuf::from(r"C:\b.png")];
    assert_eq!(parse_drop_files(&drop_files(&paths)), paths);
    assert!(parse_drop_files(&[1, 2, 3]).is_empty());
    assert!(parse_drop_files(&[0xFF; 24]).is_empty());
}
