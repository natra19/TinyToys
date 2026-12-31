use tt_core::color::loupe::SIDE;
use tt_win::window_style::Rect;

use super::*;

const SIZES: Sizes = Sizes {
    width: 208.0,
    height: 236.0,
    picture: 192.0,
    gap: 16.0,
    ring: 2.0,
};

fn monitor(x: i32, dpi: u32) -> Monitor {
    let bounds = Rect {
        x,
        y: 0,
        width: 2560,
        height: 1440,
    };
    Monitor {
        work: bounds,
        bounds,
        dpi,
    }
}

#[test]
fn sizes_are_whole_physical_pixels_at_every_usual_scale() {
    for (dpi, size, picture) in [
        (96, (208, 236), 192),
        (120, (260, 295), 240),
        (144, (312, 354), 288),
        (192, (416, 472), 384),
    ] {
        let at = geometry(Point { x: 100, y: 100 }, &monitor(0, dpi), &SIZES);
        assert_eq!((at.size, at.picture), (size, picture), "{dpi}");
    }
}

#[test]
fn flips_at_the_edges_of_a_monitor_left_of_the_primary_one() {
    let left = monitor(-2560, 96);
    let inside = geometry(Point { x: -2000, y: 100 }, &left, &SIZES);
    assert_eq!(inside.at, Point { x: -1984, y: 116 });
    let corner = geometry(Point { x: -1, y: 1439 }, &left, &SIZES);
    assert_eq!(corner.at, Point { x: -225, y: 1187 });
}

#[test]
fn shows_the_picture_one_to_one_with_the_code_and_a_fixed_box() {
    i_slint_backend_testing::init_no_event_loop();
    let appearance = Appearance {
        dark: false,
        accent: Rgb(0, 95, 184),
        high_contrast: None,
    };
    let loupe = Loupe::new(&appearance).expect("a window");
    let frame = Frame {
        at: Point { x: 100, y: 100 },
        monitor: monitor(0, 144),
        pixels: Pixels::new([Some(Rgb(47, 111, 235)); SIDE * SIDE]),
    };
    for cells in [5, 9, 15] {
        loupe.show(&frame, cells, ColorFormat::Hsl).expect("shown");
        let window = loupe.window();
        assert_eq!(window.get_picture_pixels(), 288);
        assert_eq!(window.get_picture().size().width, 288);
        assert_eq!(window.get_code(), "hsl(220, 82%, 55%)");
        let tokens = window.global::<Tokens<'_>>();
        assert_eq!(tokens.get_loupe_width(), 208.0);
    }
    loupe.redraw_code(ColorFormat::Hex);
    assert_eq!(loupe.window().get_code(), "#2F6FEB");
    let found: Vec<_> =
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(loupe.window(), "#2F6FEB")
            .collect();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].accessible_value().as_deref(), Some("#2F6FEB"));
}
