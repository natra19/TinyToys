//! Fake-reader tests for tabs inside windows in Quick Switch:
//! never at opening, setting off, Thumbnails off, sequential per-process reading,
//! late/never/post-close/post-move reads, resting-pointer stability, keys, vanished tab,
//! search on known tabs, and privacy (Debug never contains tab titles).

use std::path::PathBuf;

use slint::winit_030::winit::keyboard::NamedKey;
use slint::{ComponentHandle, Model};
use tt_core::settings::SwitcherLayout;
use tt_core::switcher::{Effect, Event, Open, RawWindow, Snapshot, WindowTab, WindowTabs};

use super::fake::{Harness, fake_tabs};
use crate::system::{ReadTab, ReadTabs, TabToken};
use crate::ui::SwitcherData;

/// Two Chrome windows sharing one PID (100), plus VS Code (200) and Notepad-unsupported app (300).
/// Window 1 is foreground, window 2 is previous (selected on Open::Forward / Open::Pinned).
fn browser_snapshot() -> Snapshot {
    let make = |window: isize, pid: u32, exe: &str, desc: &str, title: &str| RawWindow {
        window,
        pid,
        title: title.into(),
        visible: true,
        on_screen: true,
        monitor: 1,
        exe: Some(PathBuf::from(format!(r"C:\Program Files\{exe}"))),
        description: Some(desc.into()),
        ..RawWindow::default()
    };
    Snapshot {
        foreground: 1,
        windows: vec![
            make(
                1,
                100,
                "chrome.exe",
                "Google Chrome",
                "Work - Google Chrome",
            ),
            make(
                2,
                100,
                "chrome.exe",
                "Google Chrome",
                "Research - Google Chrome",
            ),
            make(
                3,
                200,
                "code.exe",
                "Visual Studio Code",
                "main.rs - Visual Studio Code",
            ),
            make(
                4,
                300,
                "msedge.exe",
                "Microsoft Edge",
                "Docs - Microsoft Edge",
            ),
        ],
    }
}

fn many_tabs(count: usize, active_idx: usize, truncated: bool) -> ReadTabs {
    let items: Vec<(String, bool)> = (0..count)
        .map(|i| {
            (
                format!("Tab {:02} · Topic {}", i + 1, i + 1),
                i == active_idx,
            )
        })
        .collect();
    let refs: Vec<(&str, bool)> = items.iter().map(|(t, a)| (t.as_str(), *a)).collect();
    fake_tabs(&refs, truncated)
}

#[test]
fn tabs_never_read_at_opening_or_when_setting_off_or_in_thumbnails() {
    // 1. Quick tap never calls app_tabs.
    std::thread::spawn(|| {
        let h = Harness::new(browser_snapshot());
        h.host.layout.set(SwitcherLayout::Columns);
        h.fake.held.set(tt_core::Modifiers::NONE);
        h.press(Open::Forward);
        h.ready();
        assert!(!h.switcher.is_open());
        assert!(h.logged("read_tabs").is_empty());
    })
    .join()
    .expect("quick tap");

    // 2. Setting `show_tabs = false`: app_tabs is NEVER called even after resting.
    std::thread::spawn(|| {
        let h = Harness::new(browser_snapshot());
        h.host.layout.set(SwitcherLayout::Columns);
        h.host.show_tabs.set(false);
        h.press(Open::Pinned);
        h.ready();
        h.advance(500);
        assert!(h.logged("read_tabs").is_empty());
        assert!(h.pending_tab_reads().is_empty());
    })
    .join()
    .expect("setting off");

    // 3. Thumbnails layout: app_tabs is NEVER called even when `show_tabs = true`.
    std::thread::spawn(|| {
        let h = Harness::new(browser_snapshot());
        h.host.layout.set(SwitcherLayout::Thumbnails);
        h.press(Open::Pinned);
        h.ready();
        h.advance(500);
        assert!(h.logged("read_tabs").is_empty());
    })
    .join()
    .expect("thumbnails");

    // 4. Never at opening (t = 0 ms), and never for windows stepped past within 80 ms!
    let h = Harness::new(browser_snapshot());
    h.host.layout.set(SwitcherLayout::Columns);
    h.press(Open::Pinned);
    h.ready();
    assert!(
        h.logged("read_tabs").is_empty(),
        "must not read tabs synchronously at opening"
    );
    // Step away from Chrome (col 0) to VS Code (col 1) within 40 ms (< 80 ms dwell).
    h.advance(40);
    h.key(NamedKey::ArrowRight);
    h.advance(200);
    assert!(
        h.logged("read_tabs").is_empty(),
        "must not read tabs for Chrome when user moved past it within 80 ms"
    );
}

#[test]
fn tabs_two_windows_of_one_process_read_sequentially_selected_first() {
    let h = Harness::new(browser_snapshot());
    h.host.layout.set(SwitcherLayout::Columns);
    h.press(Open::Pinned);
    h.ready();
    // Selected window on open is previous = window 2 (Chrome, same PID 100 as window 1).
    assert_eq!(h.selected(), Some(2));
    assert!(h.pending_tab_reads().is_empty());

    // After 80 ms rest, ONLY window 2 (the selected one) starts reading!
    h.advance(85);
    assert_eq!(h.pending_tab_reads(), [2]);
    assert_eq!(h.logged("read_tabs"), ["read_tabs 2"]);

    // While window 2 is still in flight, window 1 (same process) is NOT started yet.
    h.advance(200);
    assert_eq!(h.pending_tab_reads(), [2]);

    // Deliver window 2's 40 tabs (truncated -> badge "40+"): window 1 automatically starts next!
    assert!(h.deliver_tabs(2, many_tabs(40, 2, true)));
    assert_eq!(h.pending_tab_reads(), [1]);
    assert_eq!(h.logged("read_tabs"), ["read_tabs 2", "read_tabs 1"]);

    // Deliver window 1's 3 tabs (not truncated -> badge "3").
    assert!(h.deliver_tabs(1, many_tabs(3, 1, false)));
    assert!(h.pending_tab_reads().is_empty());

    // Verify badges and stored tabs in Columns: window 2 shows "40+", window 1 shows "3".
    let ui = h.opening().ui.clone_strong();
    let data = ui.global::<SwitcherData<'_>>();
    let items: Vec<_> = data.get_items().iter().collect();
    assert_eq!(items[0].tab_badge.as_str(), "3");
    assert_eq!(items[1].tab_badge.as_str(), "40+");
    assert_eq!(
        h.opening()
            .session
            .borrow()
            .window_tabs(1)
            .unwrap()
            .items
            .len(),
        3
    );
    assert_eq!(
        h.opening()
            .session
            .borrow()
            .window_tabs(2)
            .unwrap()
            .items
            .len(),
        40
    );
    assert!(data.get_tabs().row_count() >= 8);
}

#[test]
fn tabs_arriving_late_never_after_closing_and_after_moving_on() {
    // 1. Arrives late (while still on Chrome) -> still accepted cleanly.
    std::thread::spawn(|| {
        let h = Harness::new(browser_snapshot());
        h.host.layout.set(SwitcherLayout::List);
        h.press(Open::Pinned);
        h.ready();
        h.advance(85);
        assert_eq!(h.pending_tab_reads(), [2]);
        h.advance(600); // slow cold UIA read
        assert!(h.deliver_tabs(2, many_tabs(4, 0, false)));
        assert_eq!(
            h.opening()
                .ui
                .global::<SwitcherData<'_>>()
                .get_tabs()
                .row_count(),
            4
        );
    })
    .join()
    .expect("late");

    // 2. Never arrives (hung reader) -> keys, switching, and closing work with zero delay.
    std::thread::spawn(|| {
        let h = Harness::new(browser_snapshot());
        h.host.layout.set(SwitcherLayout::Columns);
        h.press(Open::Pinned);
        h.ready();
        h.advance(85);
        assert_eq!(h.pending_tab_reads(), [2]);
        // Never deliver window 2; user presses Enter to switch immediately!
        h.key(NamedKey::Enter);
        assert!(!h.switcher.is_open());
        assert_eq!(h.fake.front.get(), 2);
        // Token was cancelled when closing!
        assert!(
            h.fake.tab_reads.borrow()[0].token.is_cancelled(),
            "closing must cancel hung read token"
        );
        // Even a forced late delivery after closing is harmlessly ignored.
        h.deliver_tabs_forced(2, many_tabs(3, 0, false));
    })
    .join()
    .expect("never & after closing");

    // 3. Arrives after moving on to another app -> token cancelled and forced delivery dropped!
    let h = Harness::new(browser_snapshot());
    h.host.layout.set(SwitcherLayout::Columns);
    h.press(Open::Pinned);
    h.ready();
    h.advance(85);
    assert_eq!(h.pending_tab_reads(), [2]);
    // Move on to VS Code (col 1) before Chrome's read completes.
    h.key(NamedKey::ArrowRight);
    assert_eq!(h.selected(), Some(3));
    assert!(
        h.fake.tab_reads.borrow()[0].token.is_cancelled(),
        "moving to another app must cancel old read token"
    );
    // Even if a background thread raced past cancellation and delivered late, generation mismatch drops it!
    h.deliver_tabs_forced(2, many_tabs(3, 0, false));
    assert!(
        h.opening().session.borrow().window_tabs(2).is_none(),
        "late result after moving on must be dropped"
    );
}

#[test]
fn tabs_resting_pointer_never_moves_hovered_row_and_flushes_on_move() {
    let h = Harness::new(browser_snapshot());
    h.host.layout.set(SwitcherLayout::Columns);
    h.fake.motion.set(false);
    h.press(Open::Pinned);
    h.ready();
    assert_eq!(h.selected(), Some(2));

    // Locate window 2's row (2nd row in Chrome column, below window 1) and rest the pointer on it.
    let win2_rect = {
        let items = h.opening().ui.global::<SwitcherData<'_>>().get_items();
        let row = items.row_data(1).expect("window 2 row");
        assert!(row.shown);
        (row.x, row.y, row.width)
    };
    let px = win2_rect.0 + win2_rect.2 * 0.5;
    let py = win2_rect.1 + 10.0;
    h.pointer_move(px - 10.0, py); // initial pointer origin
    h.pointer_move(px, py); // real move onto window 2; pointer now rests on window 2!

    // After 80 ms, window 2 reads first. Its tabs unfold BELOW window 2, so window 2 does NOT
    // move -> applied immediately!
    h.advance(85);
    assert_eq!(h.pending_tab_reads(), [2]);
    assert!(h.deliver_tabs(2, many_tabs(3, 0, false)));
    let y2_after_own = h
        .opening()
        .ui
        .global::<SwitcherData<'_>>()
        .get_items()
        .row_data(1)
        .unwrap()
        .y;
    assert!(
        (y2_after_own - win2_rect.1).abs() < 0.5,
        "window 2's own tabs unfold below it without moving window 2"
    );
    assert_eq!(
        h.opening()
            .ui
            .global::<SwitcherData<'_>>()
            .get_tabs()
            .row_count(),
        3
    );

    // Next, window 1 (ABOVE window 2!) finishes reading. Unfolding window 1's tabs would push
    // window 2 downward under the resting pointer, so window 1's tabs MUST be deferred!
    assert_eq!(h.pending_tab_reads(), [1]);
    assert!(h.deliver_tabs(1, many_tabs(3, 0, false)));
    let y2_while_resting = h
        .opening()
        .ui
        .global::<SwitcherData<'_>>()
        .get_items()
        .row_data(1)
        .unwrap()
        .y;
    assert!(
        (y2_while_resting - win2_rect.1).abs() < 0.5,
        "window 2 under resting pointer MUST NOT move when window 1's tabs arrive"
    );
    assert!(
        h.opening().session.borrow().window_tabs(1).is_none(),
        "window 1's tabs stay deferred while pointer rests on window 2"
    );

    // As soon as the pointer moves, deferred tabs flush and appear cleanly!
    h.pointer_move(px + 2.0, py);
    assert!(
        h.opening().session.borrow().window_tabs(1).is_some(),
        "deferred tabs flush when pointer moves"
    );
    assert_eq!(
        h.opening()
            .ui
            .global::<SwitcherData<'_>>()
            .get_tabs()
            .row_count(),
        6
    );
}

#[test]
fn tabs_keys_tab_vs_arrows_right_left_enter_and_vanished_tab() {
    // 1. Columns: Right enters active tab, Left returns to window, Down/Up step through all
    //    tabs, Tab walks window-by-window, Enter on tab activates window first then select_tab.
    std::thread::spawn(|| {
        let h = Harness::new(browser_snapshot());
        h.host.layout.set(SwitcherLayout::Columns);
        h.fake.motion.set(false);
        h.press(Open::Pinned);
        h.ready();
        h.advance(85);
        assert!(h.deliver_tabs(2, many_tabs(10, 2, false))); // active tab = index 2
        assert!(h.deliver_tabs(1, many_tabs(3, 0, false)));

        // Right on window 2 enters its active tab (index 2).
        h.key(NamedKey::ArrowRight);
        assert_eq!(h.selected(), Some(2));
        assert_eq!(h.opening().session.borrow().selected_tab(), Some(2));

        // Down steps to tab 3, Up returns to tab 2, Left returns to window 2 row!
        h.key(NamedKey::ArrowDown);
        assert_eq!(h.opening().session.borrow().selected_tab(), Some(3));
        h.key(NamedKey::ArrowUp);
        assert_eq!(h.opening().session.borrow().selected_tab(), Some(2));
        h.key(NamedKey::ArrowLeft);
        assert_eq!(h.opening().session.borrow().selected_tab(), None);
        assert_eq!(h.selected(), Some(2));

        // Tab walks window-by-window (2 -> 3 VS Code, never into tabs!).
        h.key(NamedKey::Tab);
        assert_eq!(h.selected(), Some(3));
        assert_eq!(h.opening().session.borrow().selected_tab(), None);
        // Shift+Tab back to window 2 (not its tabs).
        h.press(Open::Backward);
        assert_eq!(h.selected(), Some(2));
        assert_eq!(h.opening().session.borrow().selected_tab(), None);

        // Enter on tab 2: activates window 2 FIRST, then fires select_tab 2 2 without waiting!
        h.key(NamedKey::ArrowRight);
        assert_eq!(h.opening().session.borrow().selected_tab(), Some(2));
        h.key(NamedKey::Enter);
        assert!(!h.switcher.is_open());
        assert_eq!(h.fake.front.get(), 2);
        let log = h.log();
        let act_pos = log
            .iter()
            .position(|l| l == "activate 2")
            .expect("activate 2");
        let sel_pos = log
            .iter()
            .position(|l| l == "select_tab 2 2")
            .expect("select_tab 2 2");
        assert!(act_pos < sel_pos, "window activates before tab select");
    })
    .join()
    .expect("columns keys and switch");

    // 2. Vanished tab: window STILL comes to the front cleanly, no error, switcher closes!
    std::thread::spawn(|| {
        let h = Harness::new(browser_snapshot());
        h.host.layout.set(SwitcherLayout::List);
        h.fake.motion.set(false);
        h.fake.tab_select_vanished.borrow_mut().insert(2);
        h.press(Open::Pinned);
        h.ready();
        h.advance(85);
        assert!(h.deliver_tabs(2, many_tabs(3, 1, false)));
        h.key(NamedKey::ArrowRight); // enters active tab 1
        h.key(NamedKey::Enter);
        assert!(!h.switcher.is_open());
        assert_eq!(h.fake.front.get(), 2);
        assert!(h.logged("select_tab_vanished 2 1").len() == 1);
    })
    .join()
    .expect("vanished tab");

    // 3. Enter on window row (NOT tab row): activates window only, never calls select_tab!
    let h = Harness::new(browser_snapshot());
    h.host.layout.set(SwitcherLayout::Compact);
    h.fake.motion.set(false);
    h.press(Open::Pinned);
    h.ready();
    h.advance(85);
    assert!(h.deliver_tabs(2, many_tabs(3, 1, false)));
    assert_eq!(h.opening().session.borrow().selected_tab(), None);
    h.key(NamedKey::Enter);
    assert!(!h.switcher.is_open());
    assert_eq!(h.fake.front.get(), 2);
    assert!(h.logged("select_tab").is_empty());
}

#[test]
fn tabs_search_matches_known_tabs_and_starts_no_reading() {
    let h = Harness::new(browser_snapshot());
    h.host.layout.set(SwitcherLayout::List);
    h.fake.motion.set(false);
    h.press(Open::Pinned);
    h.ready();
    h.advance(85);
    assert!(h.deliver_tabs(
        2,
        fake_tabs(
            &[
                ("Ghi chú sprint", false),
                ("Calendar", true),
                ("Pull requests", false),
            ],
            false
        )
    ));
    // Window 1 is now in flight; typing a query cancels it and starts NO new reading!
    assert_eq!(h.pending_tab_reads(), [1]);
    let reads_before = h.logged("read_tabs").len();

    // Search with ASCII folding for "ghi chu" -> matches window 2 via its known tab!
    for ch in ["g", "h", "i", " ", "c", "h", "u"] {
        h.character(ch);
    }
    h.advance(200);
    assert_eq!(
        h.logged("read_tabs").len(),
        reads_before,
        "search must never start tab reads of its own"
    );
    assert_eq!(h.selected(), Some(2));
    let ui = h.opening().ui.clone_strong();
    let tabs = ui.global::<SwitcherData<'_>>().get_tabs();
    assert_eq!(tabs.row_count(), 1);
    assert_eq!(tabs.row_data(0).unwrap().title.as_str(), "Ghi chú sprint");
}

#[test]
fn tabs_privacy_debug_never_contains_tab_titles() {
    let secret = "SECRET_PRIVATE_TAB_TITLE_98765";
    let wt = WindowTab {
        title: secret.into(),
        active: true,
    };
    let wts = WindowTabs {
        items: vec![wt.clone()],
        truncated: false,
    };
    let rt = ReadTab {
        title: secret.into(),
        active: true,
        token: TabToken::Fake(0),
    };
    let rts = ReadTabs {
        items: vec![rt.clone()],
        truncated: false,
    };
    for dump in [
        format!("{wt:?}"),
        format!("{wts:?}"),
        format!("{rt:?}"),
        format!("{rts:?}"),
        format!("{:?}", Effect::SwitchTab { window: 1, tab: 0 }),
        format!(
            "{}",
            matches!(
                Event::ClickedTab { window: 1, tab: 0 },
                Event::ClickedTab { .. }
            )
        ),
    ] {
        assert!(!dump.contains(secret), "tab title leaked in Debug: {dump}");
    }
}

#[test]
fn tabs_busy_read_retries_after_80ms_up_to_10_times_and_stops_on_cancel_search_close() {
    // 1. Busy process (e.g. cancelled read winding down after moving away and back):
    //    window stays in queue, retries every 80 ms, succeeds once free, and drains the rest.
    std::thread::spawn(|| {
        let h = Harness::new(browser_snapshot());
        h.host.layout.set(SwitcherLayout::Columns);
        h.fake.motion.set(false);
        h.press(Open::Pinned);
        h.ready();

        // Simulate Chrome PID still busy when dwell expires.
        h.fake.tab_read_busy.borrow_mut().insert(2);
        h.advance(85);
        assert_eq!(h.logged("read_tabs_busy 2").len(), 1);
        assert!(h.pending_tab_reads().is_empty());

        // Still busy after 80 ms -> retry #1 fires and keeps window 2 in the queue.
        h.advance(85);
        assert_eq!(h.logged("read_tabs_busy 2").len(), 2);

        // Process becomes free -> retry #2 starts window 2, and completing it drains window 1!
        h.fake.tab_read_busy.borrow_mut().remove(&2);
        h.advance(85);
        assert_eq!(h.pending_tab_reads(), [2]);
        assert!(h.deliver_tabs(2, many_tabs(4, 0, false)));
        assert_eq!(h.pending_tab_reads(), [1]);
        assert!(h.deliver_tabs(1, many_tabs(3, 1, false)));
        assert!(h.pending_tab_reads().is_empty());
        assert_eq!(
            h.opening()
                .session
                .borrow()
                .window_tabs(2)
                .unwrap()
                .items
                .len(),
            4
        );
        assert_eq!(
            h.opening()
                .session
                .borrow()
                .window_tabs(1)
                .unwrap()
                .items
                .len(),
            3
        );
    })
    .join()
    .expect("busy retry recovers");

    // 2. Permanently busy process stops after at most 10 retries (1 initial + 10 retries = 11).
    std::thread::spawn(|| {
        let h = Harness::new(browser_snapshot());
        h.host.layout.set(SwitcherLayout::Columns);
        h.fake.motion.set(false);
        h.fake.tab_read_busy.borrow_mut().insert(2);
        h.press(Open::Pinned);
        h.ready();

        // Advance through initial dwell + 15 retry windows (16 * 85 ms).
        for _ in 0..16 {
            h.advance(85);
        }
        assert_eq!(
            h.logged("read_tabs_busy 2").len(),
            11,
            "initial attempt + at most 10 retries"
        );
    })
    .join()
    .expect("busy retry cap");

    // 3. Retry timer stops cleanly on moving away (cancel), search, and closing.
    std::thread::spawn(|| {
        let h = Harness::new(browser_snapshot());
        h.host.layout.set(SwitcherLayout::Columns);
        h.fake.motion.set(false);
        h.fake.tab_read_busy.borrow_mut().insert(2);
        h.press(Open::Pinned);
        h.ready();
        h.advance(85);
        assert_eq!(h.logged("read_tabs_busy 2").len(), 1);
        // Move to VS Code (cancels Chrome batch + stops retry timer).
        h.key(NamedKey::ArrowRight);
        h.advance(300);
        assert_eq!(h.logged("read_tabs_busy 2").len(), 1);
    })
    .join()
    .expect("stopped on cancel");

    std::thread::spawn(|| {
        let h = Harness::new(browser_snapshot());
        h.host.layout.set(SwitcherLayout::Columns);
        h.fake.motion.set(false);
        h.fake.tab_read_busy.borrow_mut().insert(2);
        h.press(Open::Pinned);
        h.ready();
        h.advance(85);
        assert_eq!(h.logged("read_tabs_busy 2").len(), 1);
        // Typing into search stops the retry timer immediately.
        h.character("c");
        h.advance(300);
        assert_eq!(h.logged("read_tabs_busy 2").len(), 1);
    })
    .join()
    .expect("stopped on search");

    let h = Harness::new(browser_snapshot());
    h.host.layout.set(SwitcherLayout::Columns);
    h.fake.motion.set(false);
    h.fake.tab_read_busy.borrow_mut().insert(2);
    h.press(Open::Pinned);
    h.ready();
    h.advance(85);
    assert_eq!(h.logged("read_tabs_busy 2").len(), 1);
    // Closing stops the retry timer immediately.
    h.key(NamedKey::Escape);
    assert!(!h.switcher.is_open());
    h.advance(300);
    assert_eq!(h.logged("read_tabs_busy 2").len(), 1);
}

#[test]
fn tabs_not_possible_counts_as_read_with_no_tabs_and_advances_queue() {
    let h = Harness::new(browser_snapshot());
    h.host.layout.set(SwitcherLayout::Columns);
    h.fake.motion.set(false);
    // Window 2 is gone or inaccessible -> NotPossible.
    h.fake.tab_read_not_possible.borrow_mut().insert(2);
    h.press(Open::Pinned);
    h.ready();

    // After 80 ms dwell, window 2 returns NotPossible (counts as read with no tabs) and
    // TabLoader immediately moves on to window 1 in the same step without waiting or retrying.
    h.advance(85);
    assert_eq!(h.logged("read_tabs_not_possible 2").len(), 1);
    assert_eq!(h.pending_tab_reads(), [1]);
    assert!(h.deliver_tabs(1, many_tabs(3, 0, false)));
    assert!(h.pending_tab_reads().is_empty());

    // Window 1 has its 3 tabs; window 2 has none and is never retried even after moving back.
    assert_eq!(
        h.opening()
            .session
            .borrow()
            .window_tabs(1)
            .unwrap()
            .items
            .len(),
        3
    );
    assert!(h.opening().session.borrow().window_tabs(2).is_none());
    h.advance(300);
    h.key(NamedKey::ArrowUp);
    h.key(NamedKey::ArrowDown);
    h.advance(200);
    assert_eq!(
        h.logged("read_tabs_not_possible 2").len(),
        1,
        "NotPossible window counted as read and must never be retried"
    );
}

#[test]
fn a_click_on_a_tab_or_a_column_switches_and_takes_the_window_away() {
    let click = |motion: bool, click: fn(&SwitcherData<'_>)| {
        std::thread::spawn(move || {
            let h = Harness::new(browser_snapshot());
            h.host.layout.set(SwitcherLayout::Columns);
            h.fake.motion.set(motion);
            h.press(Open::Pinned);
            h.ready();
            h.advance(85);
            assert!(h.deliver_tabs(2, many_tabs(10, 2, false)));
            let opening = h.opening();
            let ui = opening.ui.clone_strong();
            let gone = std::rc::Rc::downgrade(&opening);
            drop(opening);
            click(&ui.global::<SwitcherData<'_>>());
            assert!(!h.switcher.is_open());
            for _ in 0..8 {
                h.advance(16);
            }
            h.settle();
            assert!(gone.upgrade().is_none(), "the window is hidden and dropped");
            (h.fake.front.get(), h.logged("select_tab"))
        })
        .join()
        .expect("click")
    };
    for motion in [false, true] {
        let (front, tabs) = click(motion, |data| data.invoke_tab_clicked(3));
        assert_eq!((front, tabs.len()), (2, 1), "motion {motion}");
        // the browser is the first app; its column stands for the selected window
        let (front, tabs) = click(motion, |data| data.invoke_column_clicked(0));
        assert_eq!((front, tabs.len()), (2, 0), "motion {motion}");
    }
}

#[test]
fn a_failure_while_closing_still_takes_the_window_away() {
    let h = Harness::open(browser_snapshot());
    let gone = std::rc::Rc::downgrade(&h.opening());
    h.switcher.0.guard(|inner| {
        inner.current.borrow_mut().take();
        panic!("while closing");
    });
    h.settle();
    assert!(gone.upgrade().is_none());
}
