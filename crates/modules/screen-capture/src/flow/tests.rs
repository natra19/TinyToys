mod annotate;
pub(crate) mod fake;
mod recording;
mod scrolling;

use tt_core::capture::names::Stamp;
use tt_core::capture::{Point, Rect};
use tt_win::capture_overlay::{Cursor, Escape, Handles};

pub(crate) use fake::{FakeDesk, at, pixel, rect};

use super::*;
use crate::output::Finish;

pub(super) const TAKEN: Stamp = Stamp {
    year: 2026,
    month: 12,
    day: 29,
    hour: 14,
    minute: 20,
    second: 5,
};

pub(super) fn flow_on(desk: FakeDesk) -> Flow {
    Flow::new(Box::new(desk), at(50, 50), Prefs::default(), None).expect("monitors")
}

pub(super) fn flow() -> Flow {
    flow_on(FakeDesk::default())
}

pub(super) fn key_of(flow: &mut Flow, key: Key) -> Step {
    flow.handle(Input::Key {
        key,
        shift: false,
        control: false,
    })
}

pub(super) fn char_of(flow: &mut Flow, c: char) -> Step {
    key_of(flow, Key::Char(c))
}

pub(super) fn esc(flow: &mut Flow) -> Step {
    key_of(flow, Key::Escape)
}

pub(super) fn drag(flow: &mut Flow, from: Point, to: Point) -> Step {
    flow.handle(Input::Pressed {
        at: from,
        clicks: 1,
        control: false,
    });
    flow.handle(Input::Moved { at: to });
    flow.handle(Input::Released {
        at: to,
        control: false,
    })
}

pub(super) fn ctrl_click(flow: &mut Flow, p: Point) -> Step {
    flow.handle(Input::Pressed {
        at: p,
        clicks: 1,
        control: true,
    });
    flow.handle(Input::Released {
        at: p,
        control: true,
    })
}

pub(super) fn click(flow: &mut Flow, p: Point) -> Step {
    drag(flow, p, p)
}

fn selected(flow: &Flow) -> Option<Rect> {
    flow.view().selection.map(|s| s.rect)
}

#[test]
fn hovering_outlines_a_window_with_its_title_and_size() {
    let mut flow = flow();
    flow.handle(Input::Moved { at: at(120, 130) });
    let view = flow.view();
    let outline = view.outline.expect("a window");
    assert_eq!(outline.rect, rect(100, 100, 300, 200));
    assert_eq!(outline.label, "Trip planner \u{b7} 300 \u{d7} 200");
    assert_eq!(view.magnifier, Some(at(120, 130)));
    assert!(matches!(view.escape, Escape::Closes));
    let chrome = flow.chrome();
    assert!(chrome.strip.is_some() && chrome.bar.is_none() && chrome.panel.is_none());
}

#[test]
fn a_protected_window_says_that_it_appears_black() {
    let mut flow = flow();
    flow.handle(Input::Moved { at: at(520, 130) });
    let panel = flow.chrome().panel.expect("a notice");
    assert_eq!(panel.title, "This window blocks capture.");
    assert_eq!(
        panel.body,
        "It appears black in screenshots and recordings."
    );
}

#[test]
fn a_click_takes_the_window_and_a_click_on_the_desktop_the_monitor() {
    let mut flow = flow();
    click(&mut flow, at(120, 130));
    assert_eq!(selected(&flow), Some(rect(100, 100, 300, 200)));
    assert!(flow.chrome().bar.is_some() && flow.chrome().strip.is_none());
    esc(&mut flow);
    click(&mut flow, at(-50, 200));
    assert_eq!(selected(&flow), Some(rect(-400, 0, 400, 300)));
}

#[test]
fn a_drag_across_monitors_is_composed_pixel_for_pixel() {
    let mut flow = flow();
    drag(&mut flow, at(-20, 10), at(29, 19));
    assert_eq!(selected(&flow), Some(rect(-20, 10, 50, 10)));
    let shot = flow.shot(TAKEN).expect("a shot");
    assert_eq!((shot.base.width(), shot.base.height()), (50, 10));
    let bytes = shot.base.bgra();
    assert_eq!(bytes[0..4], pixel(-20, 10));
    assert_eq!(bytes[bytes.len() - 4..], pixel(29, 19));
    assert_eq!(shot.place.work, rect(-400, 0, 400, 300));
}

#[test]
fn a_capture_needs_no_pointer() {
    let mut flow = flow();
    // the pointer starts at 50,50: on to the planner
    for _ in 0..6 {
        flow.handle(Input::Key {
            key: Key::Right,
            shift: true,
            control: false,
        });
    }
    for _ in 0..6 {
        flow.handle(Input::Key {
            key: Key::Down,
            shift: true,
            control: false,
        });
    }
    assert_eq!(key_of(&mut flow, Key::Enter), Step::Stay);
    assert_eq!(selected(&flow), Some(rect(100, 100, 300, 200)));
    key_of(&mut flow, Key::Right);
    key_of(&mut flow, Key::Up);
    flow.handle(Input::Key {
        key: Key::Left,
        shift: true,
        control: true,
    });
    assert_eq!(selected(&flow), Some(rect(101, 99, 290, 200)));
    assert_eq!(key_of(&mut flow, Key::Enter), Step::Finish(Finish::Copy));
    let save = flow.handle(Input::Key {
        key: Key::Char('S'),
        shift: false,
        control: true,
    });
    assert_eq!(save, Step::Finish(Finish::Save));
    assert_eq!(char_of(&mut flow, 'E'), Step::Finish(Finish::Preview));
    assert_eq!(key_of(&mut flow, Key::Tab), Step::FocusChrome);
}

#[test]
fn handles_resize_the_selection_and_inside_moves_it() {
    let mut flow = flow();
    drag(&mut flow, at(100, 100), at(299, 299));
    flow.handle(Input::Moved { at: at(299, 299) });
    assert_eq!(flow.view().cursor, Cursor::SizeNorthWestSouthEast);
    assert_eq!(flow.view().selection.map(|s| s.handles), Some(Handles::All));
    drag(&mut flow, at(299, 299), at(349, 279));
    assert_eq!(selected(&flow), Some(rect(100, 100, 250, 180)));
    drag(&mut flow, at(200, 200), at(190, 230));
    assert_eq!(selected(&flow), Some(rect(90, 130, 250, 180)));
    // outside starts a new area
    drag(&mut flow, at(500, 400), at(539, 439));
    assert_eq!(selected(&flow), Some(rect(500, 400, 40, 40)));
    assert_eq!(
        flow.view().selection.map(|s| s.handles),
        Some(Handles::Corners)
    );
}

#[test]
fn a_double_click_inside_copies() {
    let mut flow = flow();
    drag(&mut flow, at(100, 100), at(299, 299));
    let step = flow.handle(Input::Pressed {
        at: at(200, 200),
        clicks: 2,
        control: false,
    });
    assert_eq!(step, Step::Finish(Finish::Copy));
}

#[test]
fn window_mode_takes_the_window_by_itself() {
    let mut flow = flow();
    char_of(&mut flow, '2');
    drag(&mut flow, at(120, 130), at(160, 170));
    assert_eq!(
        selected(&flow),
        Some(rect(100, 100, 300, 200)),
        "no free area in window mode"
    );
    let patches = flow.take_patches();
    assert_eq!(patches.len(), 1, "laid over the frozen screen");
    assert_eq!(patches[0].1.bgra()[0..4], [7, 8, 9, 255]);
    let shot = flow.shot(TAKEN).expect("a shot");
    assert_eq!(shot.base.bgra()[0..4], [7, 8, 9, 255]);
    // moved, it is an area of the screen again
    key_of(&mut flow, Key::Right);
    let restored = flow.take_patches();
    assert_eq!(restored[0].1.bgra()[0..4], pixel(100, 100));
    let shot = flow.shot(TAKEN).expect("a shot");
    assert_eq!(shot.base.bgra()[0..4], pixel(101, 100));
}

#[test]
fn a_window_that_closed_is_said_and_no_longer_offered() {
    let mut flow = flow_on(FakeDesk {
        window_answer: Err(WindowError::Closed),
        ..FakeDesk::default()
    });
    char_of(&mut flow, '2');
    click(&mut flow, at(120, 130));
    assert_eq!(selected(&flow), None);
    let panel = flow.chrome().panel.expect("a message");
    assert_eq!(panel.title, "That window has closed.");
    flow.handle(Input::Moved { at: at(121, 131) });
    assert!(flow.view().outline.is_none());
}

#[test]
fn a_window_without_own_pixels_comes_from_the_frozen_screen() {
    let mut flow = flow_on(FakeDesk {
        window_answer: Err(WindowError::Unavailable),
        ..FakeDesk::default()
    });
    char_of(&mut flow, '2');
    click(&mut flow, at(120, 130));
    let shot = flow.shot(TAKEN).expect("a shot");
    assert_eq!(shot.base.bgra()[0..4], pixel(100, 100));
}

#[test]
fn the_screen_and_last_region_keys() {
    let mut flow = flow();
    char_of(&mut flow, 'L');
    assert_eq!(selected(&flow), None, "no last region yet");
    // Two monitors: `3` enters Screen mode with the picker; Enter takes the focused monitor.
    char_of(&mut flow, '3');
    assert_eq!(flow.mode(), Mode::Screen);
    assert!(flow.chrome().screen_picker.is_some());
    assert_eq!(selected(&flow), None);
    key_of(&mut flow, Key::Enter);
    assert_eq!(selected(&flow), Some(rect(0, 0, 800, 600)));

    let last_rect = rect(10, 20, 30, 40);
    let desk = Box::new(FakeDesk::default());
    let mut flow = Flow::new(
        desk,
        at(0, 0),
        Prefs::default(),
        Some(LastRegion::plain(last_rect)),
    )
    .expect("monitors");
    char_of(&mut flow, 'L');
    assert_eq!(selected(&flow), Some(last_rect));
}

#[test]
fn screen_mode_takes_single_monitor_at_once_and_lets_multi_monitor_pick_without_dragging() {
    // Single monitor: pressing `3` takes it immediately without opening the picker.
    let single = FakeDesk {
        monitors: vec![FakeDesk::default().monitors[0]],
        ..FakeDesk::default()
    };
    let mut flow_one = flow_on(single);
    char_of(&mut flow_one, '3');
    assert_eq!(selected(&flow_one), Some(rect(0, 0, 800, 600)));
    assert!(flow_one.chrome().screen_picker.is_none());

    // Two monitors: dragging does not create a free region; hovering in the panel outlines that
    // monitor; clicking takes it; `A` takes all screens joined in desktop arrangement.
    let mut flow = flow();
    char_of(&mut flow, '3');
    assert_eq!(flow.mode(), Mode::Screen);
    drag(&mut flow, at(100, 100), at(300, 300));
    // Releasing on the real desktop takes the monitor under the pointer, never a free area.
    assert_eq!(selected(&flow), Some(rect(0, 0, 800, 600)));

    esc(&mut flow);
    assert_eq!(selected(&flow), None);
    // Hover monitor 0 (the left -400..0 monitor in sorted order) from the panel -> outlines it.
    flow.handle(Input::Do(Action::HoverScreen(Some(
        crate::pick::ScreenPick::Monitor(0),
    ))));
    assert_eq!(
        flow.view().outline.as_ref().map(|o| o.rect),
        Some(rect(-400, 0, 400, 300))
    );
    // Click tile 0 -> selects the left monitor.
    flow.handle(Input::Do(Action::PickScreen(0)));
    assert_eq!(selected(&flow), Some(rect(-400, 0, 400, 300)));

    // Back to picker: arrows move spatially, `A` takes All screens.
    esc(&mut flow);
    char_of(&mut flow, 'A');
    assert_eq!(selected(&flow), Some(rect(-400, 0, 1200, 600)));
    let shot = flow.shot(TAKEN).expect("all screens shot");
    assert_eq!((shot.base.width(), shot.base.height()), (1200, 600));
    // Area on no monitor (-400..0, 300..600) stays transparent (alpha = 0).
    let empty_at = ((350 * 1200 + 10) * 4) as usize;
    assert_eq!(shot.base.bgra()[empty_at + 3], 0);
}

#[test]
fn window_mode_picker_lists_minimised_last_outlines_hovered_and_captures_covered() {
    let mut desk = FakeDesk::default();
    desk.windows.push(WindowInfo {
        id: 99,
        pid: 199,
        bounds: Rect::default(),
        title: "Minimised Mail".to_owned(),
        blocked: false,
        minimized: true,
        unlisted: false,
    });
    let taskbar = rect(0, 560, 800, 40);
    desk.windows.push(WindowInfo {
        id: 98,
        pid: 198,
        bounds: taskbar,
        title: String::new(),
        blocked: false,
        minimized: false,
        unlisted: true,
    });
    let mut flow = flow_on(desk);
    char_of(&mut flow, '2');
    let picker = flow.chrome().window_picker.expect("window picker");
    assert_eq!(picker.windows.len(), 3, "the taskbar is not listed");
    assert_eq!(
        flow.window_at(at(400, 580)).map(|w| w.id),
        Some(98),
        "a click on it still takes it"
    );
    assert!(!picker.windows[0].minimized);
    assert!(!picker.windows[1].minimized);
    assert!(picker.windows[2].minimized);
    assert_eq!(picker.windows[2].subtitle, "Minimised");

    // Hovering a visible window in the panel outlines it on the overlay.
    flow.handle(Input::Do(Action::HoverWindow(Some(2))));
    assert_eq!(
        flow.view().outline.as_ref().map(|o| o.rect),
        Some(rect(500, 100, 200, 150))
    );

    // Picking a minimised window does nothing (never restores it).
    flow.handle(Input::Do(Action::PickWindow(99)));
    assert_eq!(selected(&flow), None);

    // Picking a capturable window by handle takes it with WGC Window capture.
    flow.handle(Input::Do(Action::PickWindow(1)));
    assert_eq!(selected(&flow), Some(rect(100, 100, 300, 200)));
    assert!(flow.chrome().window_picker.is_none());
}

#[test]
fn the_delay_menu_is_a_step_of_its_own() {
    let mut flow = flow();
    char_of(&mut flow, 'D');
    assert!(flow.chrome().delay_menu.is_some());
    assert!(matches!(flow.view().escape, Escape::Reported));
    assert_eq!(esc(&mut flow), Step::Stay);
    assert!(flow.chrome().delay_menu.is_none());
    char_of(&mut flow, 'D');
    assert_eq!(char_of(&mut flow, '0'), Step::Delay(10));
    let menu = flow.handle(Input::Do(Action::Delay(5)));
    assert_eq!(menu, Step::Delay(5));
}

#[test]
fn esc_goes_back_from_a_selection_to_the_screen_and_then_closes() {
    let mut flow = flow();
    drag(&mut flow, at(100, 100), at(299, 299));
    assert!(matches!(flow.view().escape, Escape::Reported));
    assert_eq!(esc(&mut flow), Step::Stay);
    assert_eq!(selected(&flow), None);
    assert!(matches!(flow.view().escape, Escape::Closes));
    assert_eq!(esc(&mut flow), Step::Close);
}

#[test]
fn esc_drops_a_drag_first() {
    let mut flow = flow();
    flow.handle(Input::Pressed {
        at: at(100, 100),
        clicks: 1,
        control: false,
    });
    flow.handle(Input::Moved { at: at(200, 200) });
    assert_eq!(esc(&mut flow), Step::Stay);
    assert_eq!(selected(&flow), None);
    flow.handle(Input::Released {
        at: at(200, 200),
        control: false,
    });
    assert_eq!(selected(&flow), None, "the release belongs to no drag");
}

#[test]
fn no_memory_ends_the_capture() {
    let mut flow = flow_on(FakeDesk {
        no_memory: true,
        ..FakeDesk::default()
    });
    drag(&mut flow, at(100, 100), at(200, 200));
    assert_eq!(char_of(&mut flow, 'A'), Step::Fail(Failure::Memory));
    assert_eq!(flow.shot(TAKEN).err(), Some(Failure::Memory));
}

/// User's L-shape 3-monitor fixture: A (-1920,-1080), B (0,-1080), C primary (0,0 at 125 %).
fn l_shape_desk() -> FakeDesk {
    FakeDesk {
        monitors: vec![
            Monitor {
                bounds: rect(-1920, -1080, 1920, 1080),
                work: rect(-1920, -1080, 1920, 1040),
                dpi: 96,
            },
            Monitor {
                bounds: rect(0, -1080, 1920, 1080),
                work: rect(0, -1080, 1920, 1040),
                dpi: 96,
            },
            Monitor {
                bounds: rect(0, 0, 1920, 1080),
                work: rect(0, 0, 1920, 1020),
                dpi: 120,
            },
        ],
        windows: Vec::new(),
        ..FakeDesk::default()
    }
}

#[test]
fn l_shape_fixture_can_pick_every_single_tile_and_every_real_monitor() {
    let desk = l_shape_desk();
    let expected = [
        rect(-1920, -1080, 1920, 1080),
        rect(0, -1080, 1920, 1080),
        rect(0, 0, 1920, 1080),
    ];
    // Pick each tile from the Screen picker panel.
    for (idx, want) in expected.iter().enumerate() {
        let mut flow = flow_on(desk.clone());
        char_of(&mut flow, '3');
        flow.handle(Input::Do(Action::PickScreen(idx)));
        assert_eq!(selected(&flow), Some(*want), "tile {idx}");
    }
    // Plain-click each real monitor directly on the desktop.
    let centers = [at(-960, -540), at(960, -540), at(960, 540)];
    for (point, want) in centers.into_iter().zip(expected) {
        let mut flow = flow_on(desk.clone());
        char_of(&mut flow, '3');
        click(&mut flow, point);
        assert_eq!(selected(&flow), Some(want), "real monitor at {point:?}");
    }
}

#[test]
fn multi_screen_ticking_all_subsets_ctrl_click_space_and_esc_order() {
    let desk = l_shape_desk();
    let a = rect(-1920, -1080, 1920, 1080);
    let b = rect(0, -1080, 1920, 1080);
    let c = rect(0, 0, 1920, 1080);

    // Every non-empty subset via ticks + Enter / TakeTickedScreens.
    let subsets: &[(&[usize], Rect, Vec<Rect>, bool)] = &[
        (&[0], a, vec![], true),
        (&[1], b, vec![], true),
        (&[2], c, vec![], true),
        (&[0, 1], rect(-1920, -1080, 3840, 1080), vec![], true),
        (&[1, 2], rect(0, -1080, 1920, 2160), vec![], true),
        (&[0, 2], rect(-1920, -1080, 3840, 2160), vec![b], false),
        (&[0, 1, 2], rect(-1920, -1080, 3840, 2160), vec![], true),
    ];
    for (indices, want_rect, want_masked, record_allowed) in subsets {
        let mut flow = flow_on(desk.clone());
        char_of(&mut flow, '3');
        for &idx in *indices {
            flow.handle(Input::Do(Action::ToggleScreen(idx)));
        }
        let picker = flow.chrome().screen_picker.expect("picker stays open");
        assert_eq!(picker.ticked, *indices);
        // Ticked monitors keep their outlines on the real desktop.
        assert_eq!(flow.view().outlines.len(), indices.len());
        assert_eq!(flow.view().escape, Escape::Reported);

        key_of(&mut flow, Key::Enter);
        assert_eq!(selected(&flow), Some(*want_rect), "subset {indices:?}");
        assert_eq!(flow.view().masked, *want_masked, "masked for {indices:?}");
        assert!(
            matches!(
                flow.chrome().bar,
                Some(crate::toolbar::Bar::Selected(_, allowed)) if allowed == *record_allowed
            ),
            "record_allowed for {indices:?}"
        );
    }

    // Ctrl+click on a real monitor ticks it; once ticked, plain click on a tile or monitor toggles too.
    let mut flow = flow_on(desk.clone());
    char_of(&mut flow, '3');
    ctrl_click(&mut flow, at(-960, -540)); // tick A
    assert_eq!(
        flow.chrome().screen_picker.as_ref().unwrap().ticked,
        vec![0]
    );
    click(&mut flow, at(960, 540)); // plain click on C now toggles C too
    assert_eq!(
        flow.chrome().screen_picker.as_ref().unwrap().ticked,
        vec![0, 2]
    );
    // Plain PickScreen on A unticks A rather than taking it.
    flow.handle(Input::Do(Action::PickScreen(0)));
    assert_eq!(
        flow.chrome().screen_picker.as_ref().unwrap().ticked,
        vec![2]
    );
    // Space toggles the focused tile (focus is on 0 after PickScreen(0)).
    key_of(&mut flow, Key::Space);
    assert_eq!(
        flow.chrome().screen_picker.as_ref().unwrap().ticked,
        vec![0, 2]
    );

    // First Esc clears ticks and stays in Screen mode; second Esc closes the overlay.
    assert_eq!(flow.view().escape, Escape::Reported);
    assert_eq!(esc(&mut flow), Step::Stay);
    assert!(
        flow.chrome()
            .screen_picker
            .as_ref()
            .unwrap()
            .ticked
            .is_empty()
    );
    assert_eq!(flow.view().escape, Escape::Closes);
    assert_eq!(esc(&mut flow), Step::Close);
}

#[test]
fn unticked_monitor_sentinel_colour_never_appears_in_any_output_or_filter_or_last_region() {
    use tt_core::capture::document::{HideStyle, Shape};

    // Compact L-shape (same geometry, fast pixel checks): A (-60,-40 60x40), B (0,-40 60x40), C (0,0 60x40).
    let a = rect(-60, -40, 60, 40);
    let b = rect(0, -40, 60, 40);
    let c = rect(0, 0, 60, 40);
    // Unique sentinel BGRA on unticked monitor B (never produced on A or C).
    let sentinel = [0x11u8, 0xEE, 0x33, 0xFF];
    let other_b = [0xF0u8, 0x10, 0xE8, 0xFF];
    let make_desk = |b_color: [u8; 4]| FakeDesk {
        monitors: vec![
            Monitor {
                bounds: a,
                work: a,
                dpi: 96,
            },
            Monitor {
                bounds: b,
                work: b,
                dpi: 96,
            },
            Monitor {
                bounds: c,
                work: c,
                dpi: 120,
            },
        ],
        windows: Vec::new(),
        monitor_colors: vec![
            (a, [40, 80, 180, 255]),
            (b, b_color),
            (c, [180, 80, 40, 255]),
        ],
        ..FakeDesk::default()
    };

    let render_doc = |d: &FakeDesk,
                      base: &tt_core::capture::Picture,
                      doc: &tt_core::capture::document::Document| {
        let mut cache = crate::render::TextCache::new(d.raster());
        crate::render::render(
            crate::render::Scene {
                base,
                document: doc,
                draft: None,
            },
            doc.crop(),
            &mut cache,
        )
        .expect("rendered")
    };

    let run_outputs = |d: FakeDesk| {
        let mut flow = flow_on(d.clone());
        char_of(&mut flow, '3');
        flow.handle(Input::Do(Action::ToggleScreen(0)));
        flow.handle(Input::Do(Action::ToggleScreen(2)));
        flow.handle(Input::Do(Action::TakeTickedScreens));
        assert_eq!(selected(&flow), Some(rect(-60, -40, 120, 80)));
        assert_eq!(flow.view().masked, vec![b]);

        // Record is refused while hidden monitors are present.
        assert_eq!(char_of(&mut flow, 'R'), Step::Stay);
        assert_eq!(flow.mode(), Mode::Screen);
        assert!(flow.chrome().panel.is_some());

        let shot = flow.shot(TAKEN).expect("masked shot");
        let flat = render_doc(&d, &shot.base, &shot.document);
        let thumb = crate::output::resample::thumbnail(&flat, 60, 40).expect("thumbnail");

        let cross = rect(40, 10, 40, 60); // straddles A, B, C and gap
        let mut drawn = shot.document.clone();
        drawn
            .add(
                Shape::Hide {
                    area: cross,
                    style: HideStyle::Blur { sigma: 12 },
                },
                tt_core::capture::document::Style::default(),
            )
            .expect("blur");
        let blurred = render_doc(&d, &shot.base, &drawn);

        let mut pix_doc = shot.document.clone();
        pix_doc
            .add(
                Shape::Hide {
                    area: cross,
                    style: HideStyle::Pixelate { cell: 8 },
                },
                tt_core::capture::document::Style::default(),
            )
            .expect("pixelate");
        let pixelated = render_doc(&d, &shot.base, &pix_doc);

        assert_eq!(char_of(&mut flow, 'A'), Step::Stay);
        let annotated = flow.shot(TAKEN).expect("annotated shot");

        let last = flow.region().expect("last region");
        assert_eq!(last.screens, Some(vec![a, c]));
        let mut replay =
            Flow::new(Box::new(d), at(0, 0), Prefs::default(), Some(last)).expect("monitors");
        char_of(&mut replay, 'L');
        assert_eq!(replay.view().masked, vec![b]);
        let replay_shot = replay.shot(TAKEN).expect("replayed shot");

        // Resizing the selection drops the screen set and visibly clears the mask.
        replay.handle(Input::Key {
            key: Key::Left,
            shift: false,
            control: true,
        });
        assert!(replay.view().masked.is_empty());
        assert!(matches!(
            replay.chrome().bar,
            Some(crate::toolbar::Bar::Selected(_, true))
        ));

        (
            shot.base,
            flat,
            thumb,
            blurred,
            pixelated,
            annotated.base,
            replay_shot.base,
        )
    };

    let (base1, flat1, thumb1, blur1, pix1, ann1, replay1) = run_outputs(make_desk(sentinel));
    let (base2, flat2, thumb2, blur2, pix2, ann2, replay2) = run_outputs(make_desk(other_b));

    // Every pixel of unticked monitor B is [0,0,0,0], byte-for-byte identical to the lower-left gap.
    for y in 0..40u32 {
        for x in 60..120u32 {
            let off = ((y * 120 + x) * 4) as usize;
            assert_eq!(&base1.bgra()[off..off + 4], &[0, 0, 0, 0]);
        }
    }
    for y in 40..80u32 {
        for x in 0..60u32 {
            let off = ((y * 120 + x) * 4) as usize;
            assert_eq!(&base1.bgra()[off..off + 4], &[0, 0, 0, 0]);
        }
    }
    assert!(tt_core::capture::qr::read(&flat1).is_empty());

    // Sentinel absent AND every output is bit-for-bit identical regardless of what is on monitor B.
    for (p1, p2, label) in [
        (&*base1, &*base2, "shot.base"),
        (&flat1, &flat2, "flattened document"),
        (&thumb1, &thumb2, "card thumbnail"),
        (&blur1, &blur2, "blur across hidden monitor"),
        (&pix1, &pix2, "pixelate across hidden monitor"),
        (&*ann1, &*ann2, "inline annotate base"),
        (&*replay1, &*replay2, "L-key last region"),
    ] {
        for px in p1.bgra().as_chunks::<4>().0 {
            assert_ne!(*px, sentinel, "sentinel leaked into {label}");
        }
        assert_eq!(
            p1.bgra(),
            p2.bgra(),
            "changing unticked monitor B changed {label}"
        );
    }
}
