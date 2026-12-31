use super::{Recent, RecentError};
use crate::module::Rgb;

const RED: Rgb = Rgb(255, 0, 0);
const GREEN: Rgb = Rgb(0, 255, 0);
const BLUE: Rgb = Rgb(0, 0, 255);

fn parsed(text: &str) -> Recent {
    Recent::parse(text).expect("the text is readable")
}

#[test]
fn keeps_newest_first_and_moves_a_repeat_to_the_top() {
    let mut recent = Recent::default();
    for color in [RED, GREEN, BLUE, RED] {
        recent.add(color, 12);
    }
    assert_eq!(recent.colors(), [RED, BLUE, GREEN]);
}

#[test]
fn trims_the_oldest_and_keeps_none_at_limit_zero() {
    let mut recent = Recent::default();
    for color in [RED, GREEN, BLUE] {
        recent.add(color, 2);
    }
    assert_eq!(recent.colors(), [BLUE, GREEN]);
    recent.trim(1);
    assert_eq!(recent.colors(), [BLUE]);
    recent.add(RED, 0);
    assert!(recent.colors().is_empty());
}

#[test]
fn removes_one_and_clears_all() {
    let mut recent = parsed(r##"colors = ["#FF0000", "#00FF00"]"##);
    recent.remove(RED);
    recent.remove(BLUE);
    assert_eq!(recent.colors(), [GREEN]);
    recent.clear();
    assert!(recent.colors().is_empty());
}

#[test]
fn skips_bad_entries_and_repeats() {
    let text = r##"colors = ["#ff0000", "red", 5, "#12345", ["#0000FF"], "#FF0000", "#00FF00"]"##;
    assert_eq!(parsed(text).colors(), [RED, GREEN]);
}

#[test]
fn an_empty_file_or_no_list_is_an_empty_history() {
    assert!(parsed("").colors().is_empty());
    assert!(parsed("version = 2").colors().is_empty());
}

#[test]
fn damaged_text_and_a_wrong_type_are_errors() {
    for text in ["colors = [", "\u{0}\u{1}"] {
        assert!(
            matches!(Recent::parse(text), Err(RecentError::Syntax(_))),
            "{text:?}"
        );
    }
    for text in [r##"colors = "#FF0000""##, "[colors]"] {
        assert!(
            matches!(Recent::parse(text), Err(RecentError::NotAList)),
            "{text}"
        );
    }
}

#[test]
fn keeps_unknown_keys_and_round_trips_stably() {
    let mut recent = parsed("version = 2\ncolors = [\"#0000ff\"]\n[extra]\nname = \"x\"\n");
    recent.add(RED, 12);
    let text = recent.to_text();
    let again = parsed(&text);
    assert_eq!(again.colors(), [RED, BLUE]);
    assert_eq!(again.to_text(), text);
    assert!(text.contains("version = 2"));
    assert!(text.contains("[extra]\nname = \"x\""));
    recent.clear();
    assert!(recent.to_text().contains("colors = []"));
}
