use tt_core::capture::{Point, Rect};

use super::*;

fn mon(x: i32, y: i32, w: u32, h: u32, dpi: u32) -> Monitor {
    Monitor {
        bounds: Rect {
            origin: Point { x, y },
            width: w,
            height: h,
        },
        work: Rect {
            origin: Point { x, y },
            width: w,
            height: h.saturating_sub(40),
        },
        dpi,
    }
}

fn win(id: isize, title: &str, minimized: bool) -> WindowInfo {
    WindowInfo {
        id,
        pid: id as u32,
        bounds: if minimized {
            Rect::default()
        } else {
            Rect {
                origin: Point { x: 100, y: 100 },
                width: 800,
                height: 600,
            }
        },
        title: title.to_owned(),
        blocked: false,
        minimized,
        unlisted: false,
    }
}

#[test]
fn screen_map_preserves_windows_arrangement_including_negative_and_higher_monitor() {
    // 3 monitors: one left of main and higher (-1920, -240), main (0, 0), right (1920, 0).
    let monitors = [
        mon(1920, 0, 1920, 1080, 96),
        mon(0, 0, 1920, 1080, 144),
        mon(-1920, -240, 1920, 1080, 96),
    ];
    let map = ScreenMap::layout(&monitors, 420.0, 180.0);
    assert_eq!(map.tiles.len(), 3);
    // Numbered left-to-right: 1 = (-1920, -240), 2 = (0, 0), 3 = (1920, 0).
    assert_eq!(map.tiles[0].bounds().origin, Point { x: -1920, y: -240 });
    assert_eq!(map.tiles[0].number, 1);
    assert_eq!(map.tiles[1].bounds().origin, Point { x: 0, y: 0 });
    assert_eq!(map.tiles[1].number, 2);
    assert_eq!(map.tiles[2].bounds().origin, Point { x: 1920, y: 0 });
    assert_eq!(map.tiles[2].number, 3);
    // Relative vertical arrangement: tile 1 sits higher (smaller y) than tile 2 and 3.
    assert!(map.tiles[0].y < map.tiles[1].y);
    assert!((map.tiles[1].y - map.tiles[2].y).abs() < 0.5);
    assert!(map.tiles[0].x < map.tiles[1].x && map.tiles[1].x < map.tiles[2].x);
    assert_eq!(
        map.desktop,
        Rect {
            origin: Point { x: -1920, y: -240 },
            width: 5760,
            height: 1320,
        }
    );
}

#[test]
fn screen_map_arrow_navigation_moves_spatially_and_reaches_all_screens() {
    let monitors = [
        mon(-1920, -240, 1920, 1080, 96),
        mon(0, 0, 1920, 1080, 96),
        mon(1920, 0, 1920, 1080, 96),
    ];
    let map = ScreenMap::layout(&monitors, 420.0, 180.0);
    assert_eq!(
        map.step(ScreenPick::Monitor(0), 1, 0),
        ScreenPick::Monitor(1)
    );
    assert_eq!(
        map.step(ScreenPick::Monitor(1), 1, 0),
        ScreenPick::Monitor(2)
    );
    assert_eq!(map.step(ScreenPick::Monitor(2), 1, 0), ScreenPick::All);
    assert_eq!(map.step(ScreenPick::All, -1, 0), ScreenPick::Monitor(2));
    assert_eq!(
        map.step(ScreenPick::Monitor(0), -1, 0),
        ScreenPick::Monitor(0)
    );

    // Vertical arrangement
    let stacked = [mon(0, -1080, 1920, 1080, 96), mon(0, 0, 1920, 1080, 96)];
    let vmap = ScreenMap::layout(&stacked, 420.0, 180.0);
    assert_eq!(
        vmap.step(ScreenPick::Monitor(0), 0, 1),
        ScreenPick::Monitor(1)
    );
    assert_eq!(
        vmap.step(ScreenPick::Monitor(1), 0, -1),
        ScreenPick::Monitor(0)
    );
}

#[test]
fn window_filter_keeps_z_order_puts_minimised_last_and_filters_by_title() {
    let list = [
        win(1, "Notes", true),
        win(2, "Browser", false),
        win(3, "Terminal", false),
        win(4, "Mail", true),
        win(5, "Code Editor", false),
    ];
    let all = filter_windows(&list, &[3], "");
    let ids: Vec<isize> = all.iter().map(|w| w.id).collect();
    // Visible first in z-order (3 is gone), then minimised in z-order.
    assert_eq!(ids, [2, 5, 1, 4]);
    assert!(!all[0].minimized && !all[1].minimized);
    assert!(all[2].minimized && all[3].minimized);
    assert_eq!(all[2].subtitle, "Minimised");

    let filtered = filter_windows(&list, &[], "o");
    let fids: Vec<isize> = filtered.iter().map(|w| w.id).collect();
    assert_eq!(fids, [2, 5, 1]);
}

#[test]
fn panel_place_sits_at_lower_edge_and_stays_inside_scaled_and_negative_monitors() {
    for monitor in [
        mon(0, 0, 1920, 1080, 96),
        mon(0, 0, 1920, 1080, 144),
        mon(-1920, -240, 1920, 1080, 168),
    ] {
        let size = (700, 320);
        let at = panel_place(monitor, size);
        assert_eq!(at.intersect(monitor.work), Some(at));
        // Lower half of the monitor, clear of the top mode strip.
        assert!(at.origin.y > monitor.work.origin.y + 100);
    }
}

#[test]
fn l_shape_three_monitor_fixture_lays_out_all_tiles_and_computes_subsets_and_hidden() {
    use crate::flow::tests::rect;
    // User's fixture: A (-1920,-1080 1920x1080), B (0,-1080 1920x1080), C primary (0,0 1920x1080 @ 125 %).
    let a = Monitor {
        bounds: rect(-1920, -1080, 1920, 1080),
        work: rect(-1920, -1080, 1920, 1040),
        dpi: 96,
    };
    let b = Monitor {
        bounds: rect(0, -1080, 1920, 1080),
        work: rect(0, -1080, 1920, 1040),
        dpi: 96,
    };
    let c = Monitor {
        bounds: rect(0, 0, 1920, 1080),
        work: rect(0, 0, 1920, 1020),
        dpi: 120,
    };
    let map = ScreenMap::layout(&[c, a, b], 420.0, 164.0);
    assert_eq!(map.tiles.len(), 3);
    // Ordered left-to-right, then top-to-bottom: 1=A, 2=B, 3=C.
    assert_eq!(map.tiles[0].bounds(), a.bounds);
    assert_eq!(map.tiles[1].bounds(), b.bounds);
    assert_eq!(map.tiles[2].bounds(), c.bounds);
    // Every tile has room for both the top-left badge and the 24 x 24 top-right tick box.
    for tile in &map.tiles {
        assert!(tile.width >= 56.0 && tile.height >= 36.0);
    }
    // Every monitor center resolves back to its own tile index.
    assert_eq!(map.index_at(Point { x: -960, y: -540 }), Some(0));
    assert_eq!(map.index_at(Point { x: 960, y: -540 }), Some(1));
    assert_eq!(map.index_at(Point { x: 960, y: 540 }), Some(2));
    // Lower-left gap belongs to no monitor.
    assert_eq!(map.index_at(Point { x: -960, y: 540 }), None);

    // Bounding boxes and hidden monitors for every multi-screen subset.
    assert_eq!(map.bounds_of(&[0, 1]), Some(rect(-1920, -1080, 3840, 1080)));
    assert!(
        map.hidden_in(rect(-1920, -1080, 3840, 1080), &[a.bounds, b.bounds])
            .is_empty()
    );

    assert_eq!(map.bounds_of(&[1, 2]), Some(rect(0, -1080, 1920, 2160)));
    assert!(
        map.hidden_in(rect(0, -1080, 1920, 2160), &[b.bounds, c.bounds])
            .is_empty()
    );

    // Diagonal {A, C}: bounding box covers all 3840 x 2160, and unticked B lies inside it.
    let ac = map.bounds_of(&[0, 2]).expect("A + C bounds");
    assert_eq!(ac, rect(-1920, -1080, 3840, 2160));
    assert_eq!(map.hidden_in(ac, &[a.bounds, c.bounds]), vec![b.bounds]);

    // All three ticked -> no hidden monitors.
    assert!(
        map.hidden_in(ac, &[a.bounds, b.bounds, c.bounds])
            .is_empty()
    );
}
