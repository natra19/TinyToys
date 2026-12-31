//! When the thumbnail is registered and dropped.

use slint::ComponentHandle;
use slint::winit_030::winit::keyboard::NamedKey;
use tt_core::switcher::Open;

use super::fake::{Harness, four, snapshot};
use crate::ui::SwitcherData;

fn previews(h: &Harness) -> Vec<String> {
    let mut lines = h.log();
    lines.retain(|line| line.contains("preview"));
    lines
}

#[test]
fn it_waits_for_the_opening_fade() {
    let h = Harness::open(four());
    h.press(Open::Forward);
    assert!(previews(&h).is_empty());
    h.advance(101);
    assert_eq!(previews(&h), ["preview 4"]);
    let ui = h.opening().ui.clone_strong();
    assert!(ui.global::<SwitcherData<'_>>().get_preview_live());
}

#[test]
fn stepping_swaps_it_at_once_and_never_keeps_the_old_one() {
    let h = Harness::open(four());
    h.advance(250);
    h.advance(101);
    assert_eq!(previews(&h), ["preview 2"]);
    // In folded List, stepping keeps the old picture opaque underneath until the
    // new one finishes its 80 ms cross-fade (no stand-in icon in between, at most one extra
    // thumbnail even on rapid steps).
    h.key(NamedKey::ArrowDown);
    let data = h.opening().ui.clone_strong();
    let data = data.global::<SwitcherData<'_>>();
    assert!(data.get_preview_live(), "live picture stays up");
    assert!(
        !data.get_preview_fading(),
        "no stand-in icon flashes between two live pictures"
    );
    assert_eq!(h.fake.live_thumbs.get(), 2, "old + fading-in new = 1 extra");

    // Rapid steps 2 -> 4 -> 1 -> 3 before fade completes keep at most 1 extra thumbnail!
    h.key(NamedKey::ArrowDown);
    assert_eq!(h.fake.live_thumbs.get(), 2);
    h.key(NamedKey::ArrowDown);
    assert_eq!(h.fake.live_thumbs.get(), 2);
    assert_eq!(h.fake.peak_thumbs.get(), 2, "never more than 1 extra");

    // Finishing the 80 ms cross-fade reaches opacity 255 and drops the old base (2).
    for _ in 0..5 {
        h.advance(16);
    }
    assert_eq!(h.fake.live_thumbs.get(), 1);
    assert!(
        h.logged("opacity").iter().any(|l| l == "opacity 3 255"),
        "DWM opacity reached 255: {:?}",
        h.logged("opacity")
    );
    assert!(
        previews(&h).contains(&"unpreview 2".to_string()),
        "old base dropped once new picture is opaque: {:?}",
        previews(&h)
    );
}

#[test]
fn after_a_window_without_one_the_next_needs_no_wait() {
    let mut windows = snapshot(&[(1, "Editor", "a"), (2, "Editor", "b")]);
    windows.windows[0].minimized = true;
    let h = Harness::open(windows);
    h.advance(250);
    h.advance(101);
    assert_eq!(previews(&h), ["preview 2"]);
    h.key(NamedKey::ArrowDown);
    h.key(NamedKey::ArrowDown);
    assert_eq!(previews(&h)[1..], ["unpreview 2", "preview 2"]);
}

#[test]
fn closing_releases_it_at_once() {
    let h = Harness::open(four());
    h.advance(250);
    h.advance(101);
    h.switcher.close();
    assert_eq!(previews(&h), ["preview 2", "unpreview 2"]);
}

#[test]
fn without_motion_it_is_registered_at_once() {
    let h = Harness::new(four());
    h.fake.motion.set(false);
    h.press(Open::Pinned);
    h.ready();
    assert_eq!(previews(&h), ["preview 2"]);
}

#[test]
fn minimized_off_screen_and_refused_windows_keep_the_icon() {
    let mut windows = snapshot(&[(1, "Editor", "a"), (2, "Editor", "b"), (3, "Editor", "c")]);
    windows.windows[1].minimized = true;
    windows.windows[2].on_screen = false;
    let h = Harness::new(windows);
    h.fake.motion.set(false);
    h.press(Open::Pinned);
    h.ready();
    let ui = h.opening().ui.clone_strong();
    let data = ui.global::<SwitcherData<'_>>();
    assert!(data.get_has_preview() && data.get_preview_minimized() && !data.get_preview_live());
    h.key(NamedKey::ArrowDown);
    assert!(previews(&h).is_empty() && !data.get_preview_live());
    h.fake.no_preview.set(true);
    h.key(NamedKey::ArrowDown);
    assert!(previews(&h).is_empty() && !data.get_preview_live());
}

#[test]
fn thumbnails_register_only_visible_cards_and_clean_up_on_page_close_and_panic() {
    use slint::Model;

    // 35 windows -> multiple pages at 1920x1040 (20 per page)
    let raw: Vec<(isize, &str, String)> = (1..=35)
        .map(|i| {
            (
                i,
                if i % 2 == 0 { "Browser" } else { "Editor" },
                format!("Doc {i}"),
            )
        })
        .collect();
    let refs: Vec<(isize, &str, &str)> = raw.iter().map(|(i, a, t)| (*i, *a, t.as_str())).collect();
    let mut windows = snapshot(&refs);
    windows.windows[0].minimized = true; // window 1 minimized -> icon stand-in only
    windows.windows[2].on_screen = false; // window 3 off-screen -> icon stand-in only

    // Quick tap in Thumbnails registers nothing.
    std::thread::spawn({
        let windows = windows.clone();
        move || {
            let h = Harness::new(windows);
            h.host.layout.set(crate::SwitcherLayout::Thumbnails);
            h.fake.held.set(tt_core::Modifiers::NONE);
            h.press(Open::Forward);
            h.ready();
            assert!(!h.switcher.is_open());
            assert!(previews(&h).is_empty());
        }
    })
    .join()
    .expect("quick tap");

    // Full open registers only eligible visible page 1 cards, keeps them across intra-page moves,
    // swaps cleanly on page 2, and unregisters everything on close.
    let h = Harness::new(windows.clone());
    h.host.layout.set(crate::SwitcherLayout::Thumbnails);
    h.press(Open::Forward);
    h.ready();
    // Still pending/hidden -> zero thumbnails
    assert!(previews(&h).is_empty());
    h.advance(250);
    // Still in opening fade -> zero thumbnails
    assert!(previews(&h).is_empty());
    h.advance(101);
    let log1 = previews(&h);
    assert!(!log1.is_empty());
    assert!(
        !log1.contains(&"preview 1".to_string()),
        "minimized skipped"
    );
    assert!(
        !log1.contains(&"preview 3".to_string()),
        "off-screen skipped"
    );
    let visible_count = h
        .opening()
        .ui
        .global::<SwitcherData<'_>>()
        .get_items()
        .iter()
        .filter(|item| item.shown)
        .count();
    assert!(visible_count < 35, "paged");
    assert_eq!(log1.len(), visible_count - 2);

    // Moving selection within page 1 does NOT re-register or flicker any thumbnail.
    let before_move = previews(&h).len();
    h.key(NamedKey::ArrowRight);
    assert_eq!(previews(&h).len(), before_move);

    // Stepping forward crosses to page 2, dropping page 1 thumbnails.
    for _ in 0..35 {
        h.key(NamedKey::ArrowRight);
        if h.opening()
            .ui
            .global::<SwitcherData<'_>>()
            .get_page_label()
            .starts_with("Page 2")
        {
            break;
        }
    }
    let after_page = previews(&h);
    assert!(after_page.iter().any(|l| l.starts_with("unpreview ")));

    // Closing drops every remaining live thumbnail before the window goes.
    h.switcher.close();
    let final_log = previews(&h);
    let regs = final_log
        .iter()
        .filter(|l| l.starts_with("preview "))
        .count();
    let unregs = final_log
        .iter()
        .filter(|l| l.starts_with("unpreview "))
        .count();
    assert_eq!(regs, unregs, "every thumbnail unregistered on close");

    // Panic during switch still unregisters all thumbnails.
    std::thread::spawn(move || {
        let h = Harness::new(windows);
        h.host.layout.set(crate::SwitcherLayout::Thumbnails);
        h.fake.motion.set(false);
        h.press(Open::Pinned);
        h.ready();
        let target = h.selected().expect("selected");
        h.fake.explosive.set(target);
        h.key(NamedKey::Enter);
        assert!(!h.switcher.is_open());
        let log = previews(&h);
        let regs = log.iter().filter(|l| l.starts_with("preview ")).count();
        let unregs = log.iter().filter(|l| l.starts_with("unpreview ")).count();
        assert!(
            regs > 0 && regs == unregs,
            "panic unregistered all thumbnails"
        );
    })
    .join()
    .expect("panic cleanup");
}

#[test]
fn compact_layout_registers_no_thumbnails() {
    let h = Harness::new(four());
    h.host.layout.set(crate::SwitcherLayout::Compact);
    h.fake.motion.set(false);
    h.press(Open::Pinned);
    h.ready();
    h.key(NamedKey::ArrowDown);
    assert!(previews(&h).is_empty());
}

#[test]
fn hover_selects_and_coalesces_preview_without_stealing_from_keys_or_reflow() {
    use slint::Model;

    let h = Harness::open(four());
    h.advance(250);
    h.advance(101);
    assert_eq!(h.selected(), Some(2));
    assert_eq!(previews(&h), ["preview 2"]);

    // In folded List for `four()`: app 0 = Editor (1, 3, folded), app 1 = Browser (2), app 2 = Mail (4).
    let app_center = |idx: usize| {
        let apps = h.opening().ui.global::<SwitcherData<'_>>().get_fold_apps();
        let row_h = h.opening().ui.global::<SwitcherData<'_>>().get_row_height();
        let app = apps.row_data(idx).expect("app row");
        assert!(app.shown, "app {idx} shown");
        (app.x + app.width / 2.0, app.y + row_h / 2.0)
    };
    let a0 = app_center(0); // Editor -> window 1
    let a2 = app_center(2); // Mail -> window 4

    // 1. Resting pointer (first event) over app 0 selects nothing.
    h.pointer_move(a0.0, a0.1);
    assert_eq!(h.selected(), Some(2));

    // 2. Sub-threshold movement (< 4 logical px from origin) selects nothing.
    h.pointer_move(a0.0 + 2.0, a0.1 + 2.0);
    assert_eq!(h.selected(), Some(2));

    // 3. Rapid sweep past threshold across app 0 -> app 2:
    //    selection follows immediately, while preview coalesces to ONLY the last row,
    //    then cross-fades 2 -> 4 over 80 ms without dropping 2 until 4 is opaque.
    h.pointer_move(a0.0 + 6.0, a0.1);
    assert_eq!(h.selected(), Some(1));
    h.pointer_move(a2.0, a2.1);
    assert_eq!(h.selected(), Some(4));
    assert_eq!(previews(&h), ["preview 2"]);
    h.advance(40);
    assert_eq!(previews(&h), ["preview 2", "preview 4"]);
    for _ in 0..5 {
        h.advance(16);
    }
    assert_eq!(previews(&h), ["preview 2", "preview 4", "unpreview 2"]);

    // 4. Hovering folded app 0 (Editor) unfolds it after 80 ms without moving app 0's y.
    let y0_before = h
        .opening()
        .ui
        .global::<SwitcherData<'_>>()
        .get_fold_apps()
        .row_data(0)
        .unwrap()
        .y;
    h.pointer_move(a0.0 + 8.0, a0.1);
    assert_eq!(h.selected(), Some(1));
    assert!(
        !h.opening()
            .ui
            .global::<SwitcherData<'_>>()
            .get_fold_apps()
            .row_data(0)
            .unwrap()
            .unfolded,
        "must wait ~80 ms before unfolding"
    );
    h.advance(85);
    let a0_after = h
        .opening()
        .ui
        .global::<SwitcherData<'_>>()
        .get_fold_apps()
        .row_data(0)
        .unwrap();
    assert!(a0_after.unfolded, "Editor unfolded after 80 ms hover rest");
    assert!((a0_after.y - y0_before).abs() < 0.01);

    // 5. Key press after hover continues from hovered row (1), and resting pointer does not steal it back.
    h.press(Open::Forward); // 1 -> 3
    assert_eq!(h.selected(), Some(3));
    h.pointer_move(a0.0 + 8.0, a0.1);
    assert_eq!(h.selected(), Some(3));

    // 6. Releasing Alt after hovering app 2 switches to Mail (4).
    let a2_now = app_center(2);
    h.pointer_move(a2_now.0, a2_now.1);
    assert_eq!(h.selected(), Some(4));
    h.release_alt();
    assert!(!h.switcher.is_open());
    assert_eq!(h.fake.front.get(), 4);

    // 7. Search reflow moving a row under a still pointer selects nothing.
    std::thread::spawn(|| {
        let h = Harness::new(four());
        h.fake.motion.set(false);
        h.press(Open::Pinned);
        h.ready();
        let apps = h.opening().ui.global::<SwitcherData<'_>>().get_fold_apps();
        let row_h = h.opening().ui.global::<SwitcherData<'_>>().get_row_height();
        let first = apps.row_data(0).expect("app 0");
        h.pointer_move(first.x + 10.0, first.y + row_h / 2.0);
        h.pointer_move(first.x + 20.0, first.y + row_h / 2.0);
        assert_eq!(h.selected(), Some(1));
        h.character("i");
        h.character("n");
        assert_eq!(h.selected(), Some(4));
        h.pointer_move(first.x + 20.0, first.y + row_h / 2.0);
        assert_eq!(h.selected(), Some(4));
    })
    .join()
    .expect("reflow under still pointer");
}

#[test]
fn columns_at_most_one_thumbnail_waits_for_motion_and_cleans_up_on_close_and_panic() {
    use slint::Model;

    // 1. Quick tap in Columns registers nothing.
    std::thread::spawn(|| {
        let h = Harness::new(four());
        h.host.layout.set(crate::SwitcherLayout::Columns);
        h.fake.held.set(tt_core::Modifiers::NONE);
        h.press(Open::Forward);
        h.ready();
        assert!(!h.switcher.is_open());
        assert!(previews(&h).is_empty());
    })
    .join()
    .expect("columns quick tap");

    // 2. Motion on: waits for opening fade, then registers one live thumbnail per
    //    visible column (3 columns = 3 thumbnails: windows 1, 2, 4). Switching columns NEVER
    //    drops or re-registers any thumbnail; they zoom/move in place via `update`!
    let h = Harness::new(four());
    h.host.layout.set(crate::SwitcherLayout::Columns);
    h.press(Open::Forward);
    h.ready();
    assert!(previews(&h).is_empty());
    h.advance(250);
    assert!(previews(&h).is_empty());
    h.advance(101);
    assert_eq!(
        h.fake.live_thumbs.get(),
        3,
        "all 3 visible columns have previews"
    );
    let regs_after_open = previews(&h).len();
    assert_eq!(regs_after_open, 3);

    // Move Right (Browser -> Mail), then retarget at 60 ms to Editor:
    // ZERO thumbnails dropped or registered again; `update` moves them smoothly!
    h.key(NamedKey::ArrowRight);
    for _ in 0..4 {
        h.advance(16);
    }
    h.key(NamedKey::ArrowRight);
    for _ in 0..18 {
        h.advance(16);
    }
    assert_eq!(
        previews(&h).len(),
        regs_after_open,
        "no thumbnail dropped or re-registered during column changes: {:?}",
        previews(&h)
    );
    assert!(
        !h.logged("update").is_empty(),
        "thumbnails moved/zoomed via DwmUpdateThumbnailProperties"
    );
    assert!(
        !h.opening().motion_timer.running(),
        "motion timer stops cleanly once settled"
    );

    // 3. Selecting another window inside the SAME column (Editor: 1 -> 3) cross-fades over
    //    80 ms with at most ONE extra thumbnail (peak = 4 = 3 columns + 1 extra), then drops 1!
    h.key(NamedKey::ArrowDown);
    assert_eq!(h.selected(), Some(3));
    assert_eq!(
        h.fake.live_thumbs.get(),
        4,
        "3 columns + 1 cross-fade extra"
    );
    assert_eq!(
        h.fake.peak_thumbs.get(),
        4,
        "at most one extra during cross-fade"
    );
    for _ in 0..6 {
        h.advance(16);
    }
    assert_eq!(
        h.fake.live_thumbs.get(),
        3,
        "old picture dropped once new is opaque"
    );
    assert!(
        previews(&h).contains(&"unpreview 1".to_string()),
        "window 1 dropped after window 3 reached 255"
    );
    assert!(!h.opening().motion_timer.running());

    // 4. Hover sweeping across slim columns selects immediately, opens ONLY after 80 ms rest,
    //    and still never drops/re-registers any column thumbnail!
    let col_center = |col_idx: usize| {
        let cols = h.opening().ui.global::<SwitcherData<'_>>().get_columns();
        let c = cols.row_data(col_idx).expect("col");
        (c.x + c.width * 0.5, c.y + 40.0)
    };
    let c1 = col_center(1); // Browser (slim)
    let c2 = col_center(2); // Mail (slim)
    let previews_before_hover = previews(&h).len();
    h.pointer_move(c1.0, c1.1);
    h.pointer_move(c1.0 + 8.0, c1.1);
    assert_eq!(h.selected(), Some(2));
    h.advance(30);
    h.pointer_move(c2.0, c2.1);
    assert_eq!(h.selected(), Some(4));
    assert!(
        !h.opening()
            .ui
            .global::<SwitcherData<'_>>()
            .get_columns()
            .row_data(1)
            .unwrap()
            .wide,
        "swept column 1 must not open"
    );
    h.advance(85);
    assert!(
        h.opening()
            .ui
            .global::<SwitcherData<'_>>()
            .get_columns()
            .row_data(2)
            .unwrap()
            .wide,
        "column 2 opened after 80 ms rest"
    );
    for _ in 0..16 {
        h.advance(16);
    }
    assert_eq!(
        previews(&h).len(),
        previews_before_hover,
        "hover column change never drops or re-registers thumbnails"
    );

    // 5. Close drops every live thumbnail immediately.
    h.switcher.close();
    assert_eq!(h.fake.live_thumbs.get(), 0, "all thumbnails gone on close");

    // 6. Panic drops every live thumbnail too.
    std::thread::spawn(|| {
        let h = Harness::new(four());
        h.host.layout.set(crate::SwitcherLayout::Columns);
        h.fake.motion.set(false);
        h.press(Open::Pinned);
        h.ready();
        assert_eq!(h.fake.live_thumbs.get(), 3);
        h.fake.explosive.set(2);
        h.key(NamedKey::Enter);
        assert!(!h.switcher.is_open());
        assert_eq!(h.fake.live_thumbs.get(), 0, "all thumbnails gone on panic");
    })
    .join()
    .expect("columns panic cleanup");

    // 7. Minimized column keeps its stand-in icon (`preview_live == false`) while other
    //    columns keep their live thumbnails, with zero re-registrations on moving back/forth.
    std::thread::spawn(|| {
        let mut windows = four();
        windows.windows[3].minimized = true; // Mail (col 2) minimized
        let h = Harness::new(windows);
        h.host.layout.set(crate::SwitcherLayout::Columns);
        h.press(Open::Forward);
        h.ready();
        h.advance(250);
        h.advance(101);
        assert_eq!(
            h.fake.live_thumbs.get(),
            2,
            "only non-minimized columns register"
        );
        let cols = h.opening().ui.global::<SwitcherData<'_>>().get_columns();
        assert!(cols.row_data(0).unwrap().preview_live);
        assert!(cols.row_data(1).unwrap().preview_live);
        assert!(!cols.row_data(2).unwrap().preview_live);
        assert!(cols.row_data(2).unwrap().preview_minimized);
        let count_before = previews(&h).len();
        h.key(NamedKey::ArrowRight);
        for _ in 0..16 {
            h.advance(16);
        }
        h.key(NamedKey::ArrowLeft);
        for _ in 0..16 {
            h.advance(16);
        }
        assert_eq!(
            previews(&h).len(),
            count_before,
            "moving to minimized column and back never re-registers live columns"
        );
    })
    .join()
    .expect("columns minimized stand-in");
}

#[test]
fn columns_hover_dwell_keeps_open_column_preview_on_its_own_window() {
    use slint::Model;

    // App 0 (Editor) has two windows (1 and 3); App 1 (Browser) has window 2; App 2 (Mail) has 4.
    let h = Harness::new(four());
    h.host.layout.set(crate::SwitcherLayout::Columns);
    h.press(Open::Pinned);
    h.ready();
    // Move to Editor (column 0) and select its second row (window 3).
    h.key(NamedKey::ArrowLeft);
    h.key(NamedKey::ArrowDown);
    assert_eq!(h.selected(), Some(3));
    for _ in 0..18 {
        h.advance(16);
    }
    assert_eq!(h.fake.live_thumbs.get(), 3);
    assert!(
        h.opening()
            .preview
            .borrow()
            .column_snapshots()
            .iter()
            .any(|&(app, win, _, _)| app == 0 && win == 3),
        "open column 0 pictures window 3"
    );
    let count_before_hover = previews(&h).len();

    // Hover onto slim column 1 (Browser): marker moves immediately to window 2, while
    // column 0 stays open during the 80 ms dwell. Column 0's live thumbnail MUST stay on
    // window 3 (never dropped or switched to window 1 or 2)!
    let c1 = {
        let cols = h.opening().ui.global::<SwitcherData<'_>>().get_columns();
        let c = cols.row_data(1).expect("browser column");
        assert!(!c.wide, "browser starts slim");
        (c.x + c.width * 0.5, c.y + 40.0)
    };
    h.pointer_move(c1.0, c1.1);
    h.pointer_move(c1.0 + 8.0, c1.1);
    assert_eq!(h.selected(), Some(2));
    h.advance(40);
    assert!(
        h.opening()
            .ui
            .global::<SwitcherData<'_>>()
            .get_columns()
            .row_data(0)
            .unwrap()
            .wide,
        "column 0 still wide during 80 ms dwell"
    );
    assert!(
        h.opening()
            .preview
            .borrow()
            .column_snapshots()
            .iter()
            .any(|&(app, win, _, _)| app == 0 && win == 3),
        "column 0 keeps window 3 during hover dwell"
    );
    assert_eq!(
        previews(&h).len(),
        count_before_hover,
        "zero thumbnails dropped or re-registered during hover dwell"
    );

    // Once the 80 ms dwell completes, column 1 opens and zooms in place (still zero drops/re-regs!),
    // while column 0 shrinks to slim still picturing its last-selected window 3!
    h.advance(50);
    for _ in 0..16 {
        h.advance(16);
    }
    assert_eq!(
        previews(&h).len(),
        count_before_hover,
        "opening hovered column keeps all thumbnails registered in place"
    );
    assert!(
        h.opening()
            .preview
            .borrow()
            .column_snapshots()
            .iter()
            .any(|&(app, win, _, _)| app == 0 && win == 3),
        "slim column 0 remembers its last-selected window 3"
    );
}
