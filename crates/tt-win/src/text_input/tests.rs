use super::{Step, step};

#[test]
fn separated_halves_make_one_character() {
    assert_eq!(step(None, 0xD83D, false), Step::Hold(0xD83D));
    assert_eq!(
        step(Some(0xD83D), 0xDE00, false),
        Step::Deliver('\u{1F600}')
    );
}

#[test]
fn everything_else_is_left_to_the_window() {
    // halves that follow each other
    assert_eq!(step(None, 0xD83D, true), Step::Pass);
    // a second half alone, and ordinary characters, also after a first half
    assert_eq!(step(None, 0xDE00, false), Step::Pass);
    assert_eq!(step(None, 0x61, false), Step::Pass);
    assert_eq!(step(Some(0xD83D), 0x61, false), Step::Pass);
}
