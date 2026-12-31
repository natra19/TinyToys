use super::*;

const fn rgb(r: u8, g: u8, b: u8) -> Rgb8Pixel {
    Rgb8Pixel { r, g, b }
}

const PALETTE: Palette = Palette {
    background: rgb(255, 255, 255),
    area: rgb(200, 180, 190),
    grid: rgb(100, 100, 100),
    line: rgb(10, 20, 30),
};

struct Picture(SharedPixelBuffer<Rgb8Pixel>);

impl Picture {
    fn of(runs: &[Run], width: u32, height: u32, scale: f32, grid: bool) -> Self {
        let plot = Plot {
            runs,
            width,
            height,
            scale,
            grid,
            thin: !grid,
            right: 0.0,
            dot: None,
        };
        Self(draw(plot, PALETTE).expect("a picture"))
    }

    fn at(&self, x: u32, y: u32) -> Rgb8Pixel {
        self.0.as_slice()[(y * self.0.width() + x) as usize]
    }

    fn column_has_line(&self, x: u32) -> bool {
        // mostly ink: an antialiased line need not cover a whole pixel
        (0..self.0.height()).any(|y| self.at(x, y).r < 120)
    }
}

#[test]
fn a_gap_between_runs_stays_empty() {
    let runs = [vec![(0.0, 0.5), (0.3, 0.5)], vec![(0.7, 0.5), (1.0, 0.5)]];
    let picture = Picture::of(&runs, 100, 40, 1.0, false);
    assert!(picture.column_has_line(10));
    assert!(picture.column_has_line(90));
    for y in 0..40 {
        assert_eq!(picture.at(50, y), PALETTE.background, "row {y}");
    }
}

#[test]
fn the_area_lies_below_the_line() {
    let picture = Picture::of(&[vec![(0.0, 0.5), (1.0, 0.5)]], 60, 40, 1.0, false);
    assert_eq!(picture.at(30, 35), PALETTE.area);
    assert_eq!(picture.at(30, 5), PALETTE.background);
}

#[test]
fn values_outside_the_axis_are_clipped_to_the_frame() {
    let picture = Picture::of(&[vec![(-0.5, 3.0), (1.5, -2.0)]], 50, 30, 1.0, false);
    assert!(picture.column_has_line(25));
    let flat = Picture::of(&[vec![(0.0, 9.0), (1.0, 9.0)]], 50, 30, 1.0, false);
    assert!(flat.at(25, 0).r < 120);
    assert_eq!(flat.at(25, 3), PALETTE.area);
}

#[test]
fn the_line_and_gridlines_grow_with_the_scale() {
    let thickness = |scale: f32| {
        let size = (60.0 * scale) as u32;
        let picture = Picture::of(&[vec![(0.0, 0.6), (1.0, 0.6)]], size, size, scale, true);
        let inked = (0..size)
            .filter(|&y| picture.at(size * 3 / 8, y) == PALETTE.line)
            .count();
        let gridded = (0..size)
            .filter(|&y| picture.at(size * 3 / 8, y) == PALETTE.grid)
            .count();
        (inked, gridded)
    };
    let (line, grid) = thickness(1.0);
    let (line2, grid2) = thickness(2.0);
    assert!(line2 > line);
    assert!(grid2 >= grid + 2, "{grid} {grid2}");
}

#[test]
fn a_lone_sample_is_a_dot() {
    let picture = Picture::of(&[vec![(0.5, 0.5)]], 40, 40, 2.0, false);
    assert!(picture.column_has_line(20));
    assert!(!picture.column_has_line(2));
}

#[test]
fn no_size_gives_no_picture() {
    let plot = Plot {
        runs: &[],
        width: 0,
        height: 10,
        scale: 1.0,
        grid: true,
        thin: false,
        right: 0.0,
        dot: None,
    };
    assert!(draw(plot, PALETTE).is_none());
}

#[test]
fn the_newest_sample_has_a_dot_inside_the_room_left_for_it() {
    let ring = rgb(0, 200, 0);
    let runs = [vec![(0.0, 0.5), (1.0, 1.0)]];
    let plot = Plot {
        runs: &runs,
        width: 80,
        height: 40,
        scale: 1.0,
        grid: true,
        thin: false,
        right: 32.0,
        dot: Some(ring),
    };
    let picture = Picture(draw(plot, PALETTE).expect("a picture"));
    // the data ends where the room begins, and the dot is whole at the top of the axis
    let top = edge(1.0, true) as u32;
    assert_eq!(picture.at(48, top), PALETTE.line);
    assert_eq!(picture.at(52, top), ring);
    assert_eq!(picture.at(70, top), PALETTE.background);
}

#[test]
fn the_area_stands_on_the_line_at_zero() {
    for scale in [1.0, 1.5, 2.0] {
        let picture = Picture::of(&[vec![(0.0, 0.5), (1.0, 0.5)]], 80, 60, scale, true);
        // between the gridlines that go down
        let column: Vec<Rgb8Pixel> = (0..60).map(|y| picture.at(30, y)).collect();
        let zero = column
            .iter()
            .rposition(|&p| p == PALETTE.grid)
            .expect("a line");
        assert!(
            column[zero + 1..].iter().all(|&p| p == PALETTE.background),
            "{scale}: {column:?}"
        );
    }
}
