use super::*;

fn tile(note: &str, missing: bool) -> TileText {
    TileText {
        id: "value",
        name: "Value",
        value: "1".to_owned(),
        note: note.to_owned(),
        missing,
    }
}

#[test]
fn a_missing_value_takes_two_columns_and_rows_wrap() {
    let tiles = [tile("", false), tile("Why.", true), tile("", false)];
    let (places, height) = place(&tiles, 3);
    let at = |column, span, top| Place { column, span, top };
    assert_eq!(
        places,
        [at(0, 1, 0.0), at(1, 2, 0.0), at(0, 1, NOTED + GAP)]
    );
    assert_eq!(height, NOTED + GAP + LINE);
}

#[test]
fn the_thermal_note_and_a_single_column_take_no_extra_room() {
    let (places, height) = place(&[tile(THERMAL_NOTE, false)], 4);
    assert_eq!((places[0].span, height), (1, LINE));
    let (places, _) = place(&[tile("Why.", true)], 1);
    assert_eq!(places[0].span, 1);
}

#[test]
fn a_long_value_takes_two_columns() {
    let mut long = tile("", false);
    long.value = "Plugged in, not charging".to_owned();
    assert_eq!(place(&[long], 4).0[0].span, 2);
}

#[test]
fn nothing_takes_no_height() {
    assert_eq!(place(&[], 4).1, 0.0);
}
