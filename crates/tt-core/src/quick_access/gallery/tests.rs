use super::*;

fn height(tiles: usize, folders: usize) -> f32 {
    let metrics = Style::of_board(tiles, folders).metrics();
    arrange_tiles(tiles, &metrics, metrics.width).height
}

#[test]
fn a_few_loose_pins_get_the_small_popup_and_a_folder_does_not() {
    assert_eq!(Style::of_board(0, 0), Style::Few);
    assert_eq!(Style::of_board(6, 0), Style::Few);
    assert_eq!(Style::of_board(6, 1), Style::Grid);
    assert_eq!(Style::of_board(7, 0), Style::Grid);
}

#[test]
fn the_measures_of_the_design() {
    assert_eq!(height(23, 0), 4.0 * 102.0 + 3.0 * 4.0);
    assert_eq!(height(6, 0), 2.0 * 110.0 + 12.0);
    assert_eq!(height(0, 0), 0.0);
}

#[test]
fn a_narrow_board_drops_columns_and_keeps_tiles_wide_enough() {
    let metrics = Style::Grid.metrics();
    let narrow = arrange_tiles(8, &metrics, 400.0);
    assert_eq!(narrow.columns, 3);
    assert!(narrow.tiles.iter().all(|tile| tile.width >= MIN_TILE_WIDTH));
}

#[test]
fn a_folder_shows_four_columns_and_three_rows_then_scrolls() {
    let small = arrange_folder_panel(4, 766.0, 475.0);
    assert_eq!(small.columns, FOLDER_PANEL_COLS);
    assert_eq!(small.content_h, small.viewport_h);
    let large = arrange_folder_panel(20, 766.0, 475.0);
    assert_eq!(large.viewport_h, 3.0 * 102.0 + 2.0 * 4.0);
    assert!(large.content_h > large.viewport_h);
    assert!(large.panel.bottom() <= 475.0);
}
