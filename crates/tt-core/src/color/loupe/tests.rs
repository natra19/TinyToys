use super::*;

const LOOK: Look = Look {
    off_screen: Rgb(9, 9, 9),
    ring: Rgb(255, 255, 255),
    ring_edge: Rgb(0, 0, 0),
    ring_width: 2,
};

/// Each cell's red is its column and its green its row.
fn numbered() -> Pixels {
    let mut cells = [None; SIDE * SIDE];
    for (index, cell) in cells.iter_mut().enumerate() {
        *cell = Some(Rgb((index % SIDE) as u8, (index / SIDE) as u8, 100));
    }
    Pixels::new(cells)
}

fn pixel(picture: &[u8], side: usize, x: usize, y: usize) -> Rgb {
    let at = (y * side + x) * 3;
    Rgb(picture[at], picture[at + 1], picture[at + 2])
}

#[test]
fn reads_cells_by_column_and_row() {
    let pixels = numbered();
    assert_eq!(pixels.at(3, 2), Some(Rgb(3, 2, 100)));
    assert_eq!(pixels.center(), Some(Rgb(7, 7, 100)));
    assert_eq!(pixels.at(SIDE, 0), None);
    assert_eq!(pixels.at(0, SIDE), None);
    assert_eq!(format!("{pixels:?}"), "Pixels");
}

#[test]
fn zoom_steps_through_the_sizes_and_clamps() {
    let mut cells = 15;
    for expected in [11, 9, 7, 5, 5] {
        cells = zoom(cells, 1);
        assert_eq!(cells, expected);
    }
    for expected in [7, 9, 11, 15, 15] {
        cells = zoom(cells, -1);
        assert_eq!(cells, expected);
    }
    assert_eq!(zoom(DEFAULT_ZOOM, 0), 9);
    assert_eq!(zoom(9, i32::MAX), 5);
    assert_eq!(zoom(9, i32::MIN), 15);
    assert_eq!(zoom(100, 0), 15);
    assert_eq!(zoom(0, 0), 5);
}

#[test]
fn enlarges_the_central_cells_at_uneven_sizes() {
    for cells in ZOOM_STEPS {
        for side in [100, 137, 200] {
            let look = Look {
                ring_width: 0,
                ..LOOK
            };
            let picture = enlarge(&numbered(), cells, side, &look);
            assert_eq!(picture.len(), side * side * 3);
            for cell in 0..cells {
                let shown = (SIDE / 2 - cells / 2 + cell) as u8;
                let (from, to) = (cell * side / cells, (cell + 1) * side / cells);
                for at in [from, to - 1] {
                    assert_eq!(pixel(&picture, side, at, 0).0, shown);
                    assert_eq!(pixel(&picture, side, 0, at).1, shown);
                }
            }
        }
    }
}

#[test]
fn outlines_the_centre_cell_without_covering_it() {
    for cells in ZOOM_STEPS {
        let side = 137;
        let picture = enlarge(&numbered(), cells, side, &LOOK);
        let from = cells / 2 * side / cells;
        let to = (cells / 2 + 1) * side / cells;
        for x in from..to {
            for y in from..to {
                assert_eq!(pixel(&picture, side, x, y), Rgb(7, 7, 100));
            }
        }
        for at in [from - 2, from - 1, to, to + 1] {
            assert_eq!(pixel(&picture, side, at, from), LOOK.ring);
            assert_eq!(pixel(&picture, side, from, at), LOOK.ring);
        }
        for at in [from - 3, to + 2] {
            assert_eq!(pixel(&picture, side, at, from), LOOK.ring_edge);
            assert_eq!(pixel(&picture, side, from, at), LOOK.ring_edge);
        }
    }
}

#[test]
fn draws_off_screen_cells_neutral() {
    let picture = enlarge(&Pixels::new([None; SIDE * SIDE]), 9, 90, &LOOK);
    assert_eq!(pixel(&picture, 90, 0, 0), LOOK.off_screen);
    assert_eq!(pixel(&picture, 90, 45, 45), LOOK.off_screen);
}

#[test]
fn survives_tiny_pictures_and_odd_arguments() {
    for side in [0, 1, 3, 14] {
        for cells in [0, 1, 4, 15, 99] {
            let look = Look {
                ring_width: usize::MAX,
                ..LOOK
            };
            assert_eq!(
                enlarge(&numbered(), cells, side, &look).len(),
                side * side * 3
            );
        }
    }
}

const SIZE: (i32, i32) = (100, 120);
const SCREEN: (i32, i32, i32, i32) = (0, 0, 1920, 1080);

#[test]
fn places_right_and_below_and_flips_each_axis() {
    assert_eq!(place((500, 500), SIZE, 20, SCREEN), (520, 520));
    assert_eq!(place((1900, 500), SIZE, 20, SCREEN), (1780, 520));
    assert_eq!(place((500, 1070), SIZE, 20, SCREEN), (520, 930));
    assert_eq!(place((1919, 1079), SIZE, 20, SCREEN), (1799, 939));
    assert_eq!(place((0, 0), SIZE, 20, SCREEN), (20, 20));
}

#[test]
fn works_on_a_monitor_with_negative_coordinates() {
    let left = (-2560, -300, 2560, 1440);
    assert_eq!(place((-2560, -300), SIZE, 20, left), (-2540, -280));
    assert_eq!(place((-1, 1139), SIZE, 20, left), (-121, 999));
}

#[test]
fn never_covers_the_cursor_and_stays_inside_when_it_can() {
    let boxes = [(100, 120), (700, 100), (100, 500), (700, 500)];
    for bounds in [(0, 0, 1000, 600), (-1000, -600, 1000, 600)] {
        for size in boxes {
            for gap in [0, 24] {
                for x in (bounds.0..bounds.0 + bounds.2)
                    .step_by(37)
                    .chain([bounds.0 + bounds.2 - 1])
                {
                    for y in (bounds.1..bounds.1 + bounds.3)
                        .step_by(31)
                        .chain([bounds.1 + bounds.3 - 1])
                    {
                        let (left, top) = place((x, y), size, gap, bounds);
                        let covered =
                            (left..left + size.0).contains(&x) && (top..top + size.1).contains(&y);
                        assert!(!covered, "cursor {x},{y} size {size:?} gap {gap}");
                        if size == (100, 120) {
                            assert!(left >= bounds.0 && left + size.0 <= bounds.0 + bounds.2);
                            assert!(top >= bounds.1 && top + size.1 <= bounds.1 + bounds.3);
                        }
                    }
                }
            }
        }
    }
}
