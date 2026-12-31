//! Warm popup lifecycle, clean reopen, hand-edit detection, early key buffering, panic
//! recovery, scale/theme updates while hidden, and multi-monitor icon pre-warming.

use std::time::{Duration, Instant};

use i_slint_backend_testing::mock_elapsed_time;
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};
use tt_win::shell_items::IconImage;

use super::fake::{Setup, settle};
use super::fixtures::{LOOSE, SMALL, mail};
use crate::desktop::Signal;
use crate::ui::{Pk, Tokens};

fn solid_icon(side: u32) -> IconImage {
    IconImage {
        width: side,
        height: side,
        rgba: vec![200u8; (side * side * 4) as usize],
    }
}

#[test]
fn second_opening_is_clean_after_search_folder_menu_drag_and_dialog() {
    let setup = Setup::open(Some(SMALL));

    // Dirty every layer: search, switch tab, open folder, open menu, open picker, open dialog.
    setup.type_text("mail");
    assert!(setup.qa(|qa| qa.get_searching()));
    setup.key(Key::Escape);
    setup.click("qa-view-recent");
    assert_eq!(setup.qa(|qa| qa.get_view()), 2);
    setup.click("qa-view-pinned");
    setup.click("qa-group-1");
    assert!(setup.qa(|qa| qa.get_folder().shown));
    setup.click("qa-folder-more");
    assert!(setup.qa(|qa| qa.get_menu().shown));
    setup.key(Key::Escape);
    setup.click("qa-folder-add");
    assert!(setup.ui().global::<Pk>().get_shown());
    // Also trigger a Windows browse dialog while picker is open.
    setup.click("qa-browse-file");
    assert!(setup.desktop.dialog.borrow().is_some());

    // Close and park the warm window.
    setup.popup.close();
    setup.settle();
    assert!(!setup.popup.is_open());
    assert!(setup.popup.has_warm_window());

    // Reopen: every piece of chrome and state starts completely clean.
    setup.show();
    assert!(setup.popup.is_open());
    assert!(setup.qa(|qa| qa.get_shown()));
    assert_eq!(setup.qa(|qa| qa.get_view()), 0);
    assert!(!setup.qa(|qa| qa.get_searching()));
    assert!(setup.qa(|qa| qa.get_tiled()));
    assert!(!setup.qa(|qa| qa.get_folder().shown));
    assert!(!setup.qa(|qa| qa.get_folder().there));
    assert!(!setup.qa(|qa| qa.get_menu().shown));
    assert!(!setup.qa(|qa| qa.get_drag().active));
    assert!(!setup.qa(|qa| qa.get_card().shown));
    assert!(!setup.qa(|qa| qa.get_rail_selected()));
    assert_eq!(setup.qa(|qa| qa.get_error()), "");
    assert_eq!(setup.qa(|qa| qa.get_status()), "");
    assert!(!setup.ui().global::<Pk>().get_shown());
    assert_eq!(
        setup.element("qa-filter").accessible_value().as_deref(),
        Some("")
    );
    assert_eq!(setup.selected(), "Tools");
}

#[test]
fn hand_edited_file_appears_on_warm_opening() {
    let setup = Setup::open(Some(LOOSE));
    assert_eq!(setup.shown().len(), 5);
    setup.popup.close();
    setup.settle();
    assert!(setup.popup.has_warm_window());

    // Hand-edit quick-access.toml on disk while the popup is hidden.
    let edited = format!(
        "{LOOSE}\n[[group.item]]\ntype = \"app\"\napp_id = \"Contoso.Calendar\"\nname = \"Calendar\"\n"
    );
    std::fs::write(setup.folder.path().join("quick-access.toml"), edited).expect("written");

    // Reopening shows the cached layout at once (synchronously, before workers run),
    // and once the stamp-check worker runs, the hand-edited item appears.
    setup.popup.toggle(Instant::now());
    assert!(setup.popup.is_open());
    assert_eq!(setup.shown().len(), 5, "cached layout shown immediately");
    setup.settle();
    setup.signal(Signal::Focused(7));
    assert!(
        setup.shown().iter().any(|s| s.starts_with("Calendar")),
        "hand edit applied: {:?}",
        setup.shown()
    );
}

#[test]
fn switching_off_drops_warm_window_and_caches() {
    i_slint_backend_testing::init_no_event_loop();
    let setup = Setup::closed(Some(LOOSE));
    setup
        .desktop
        .shell
        .0
        .lock()
        .expect("fake")
        .icons
        .insert(mail(), solid_icon(40));
    setup.popup.prepare();
    // Advance past WARM_DELAY (50 ms) and drain workers.
    for _ in 0..4 {
        mock_elapsed_time(Duration::from_millis(30));
        settle(&setup.desktop);
    }
    assert!(setup.popup.has_warm_window());
    assert!(setup.popup.icon_cache_bytes() > 0);

    // Turning Quick Access off drops everything.
    setup.popup.set_enabled(false);
    settle(&setup.desktop);
    assert!(!setup.popup.is_open());
    assert!(!setup.popup.has_warm_window());
    assert_eq!(setup.popup.icon_cache_bytes(), 0);
    assert!(setup.popup.inner().cached.borrow().is_none());
}

#[test]
fn theme_and_scale_change_while_hidden_apply_before_showing() {
    let setup = Setup::open(Some(SMALL));
    assert!(!setup.ui().global::<Tokens<'_>>().get_dark());
    assert!(!setup.ui().global::<Tokens<'_>>().get_high_contrast());
    assert_eq!(setup.qa(|qa| qa.get_scale()), 1.0);

    setup.popup.close();
    setup.settle();
    assert!(setup.popup.has_warm_window());

    // Change theme, high contrast, and monitor DPI while hidden.
    setup.host.dark.set(true);
    setup.host.contrast.set(true);
    let mut screen = setup.desktop.screen.get();
    screen.scale = 1.5;
    screen.work = (0, 0, 2880, 1560);
    screen.bounds = (0, 0, 2880, 1620);
    setup.desktop.screen.set(screen);

    setup.show();
    assert!(setup.ui().global::<Tokens<'_>>().get_dark());
    assert!(setup.ui().global::<Tokens<'_>>().get_high_contrast());
    assert_eq!(setup.qa(|qa| qa.get_scale()), 1.5);
}

#[test]
fn letters_typed_before_focus_and_before_layout_load_are_not_lost() {
    i_slint_backend_testing::init_no_event_loop();
    let setup = Setup::closed(Some(LOOSE));
    // Cold open: layout worker has NOT run yet and Signal::Focused has NOT arrived yet.
    setup.popup.toggle(Instant::now());
    assert!(setup.popup.is_open());
    for ch in ["m", "a", "i", "l"] {
        let win = setup.ui();
        win.window()
            .dispatch_event(WindowEvent::KeyPressed { text: ch.into() });
        win.window()
            .dispatch_event(WindowEvent::KeyReleased { text: ch.into() });
    }
    // Now finish loading and focus.
    setup.settle();
    setup.signal(Signal::Focused(7));
    assert_eq!(
        setup.element("qa-filter").accessible_value().as_deref(),
        Some("mail")
    );
    assert_eq!(setup.shown(), ["Contoso Mail, Pinned"]);
}

#[test]
fn panic_destroys_warm_window_and_next_opening_creates_a_fresh_one() {
    let setup = Setup::open(Some(SMALL));
    setup.popup.inner().contained(|| panic!("simulated fault"));
    settle(&setup.desktop);
    assert!(!setup.popup.is_open());
    assert!(
        !setup.popup.has_warm_window(),
        "panicked window must not be reused"
    );

    // Next opening works cleanly with a new window.
    setup.show();
    assert!(setup.popup.is_open());
    assert_eq!(setup.shown().len(), 2);
}

#[test]
fn no_timers_run_while_hidden_and_reopen_cancels_closing_fade() {
    i_slint_backend_testing::init_no_event_loop();
    let setup = Setup::closed(Some(SMALL));
    setup.desktop.motion.set(true);
    setup.show();

    // Move pointer over rail so rail timer starts, then close.
    let entry = setup.element("qa-rail-new-note");
    let pos = entry.absolute_position();
    let sz = entry.size();
    setup
        .ui()
        .window()
        .dispatch_event(WindowEvent::PointerMoved {
            position: LogicalPosition::new(pos.x + sz.width - 10.0, pos.y + sz.height * 0.5),
        });
    setup.popup.toggle(Instant::now());
    assert!(!setup.popup.is_open());

    // Immediately reopen during the 80 ms closing fade: fade must cancel cleanly and open at once.
    setup.popup.toggle(Instant::now());
    assert!(setup.popup.is_open());
    assert!(setup.qa(|qa| qa.get_shown()));
    setup.settle();
    setup.signal(Signal::Focused(7));
    assert!(setup.popup.is_open());

    // Now close and let fade complete; while hidden, Qa.shown is false and advancing time
    // leaves the popup hidden and quiet.
    setup.popup.toggle(Instant::now());
    for _ in 0..10 {
        mock_elapsed_time(Duration::from_millis(30));
        settle(&setup.desktop);
    }
    assert!(!setup.popup.is_open());
    assert!(setup.popup.has_warm_window());
    let hides_before = setup.desktop.hide_calls.get();
    for _ in 0..20 {
        mock_elapsed_time(Duration::from_millis(50));
    }
    assert_eq!(setup.desktop.hide_calls.get(), hides_before);
}

#[test]
fn prewarm_loads_icons_for_all_connected_monitor_scales() {
    i_slint_backend_testing::init_no_event_loop();
    let setup = Setup::closed(Some(LOOSE));
    *setup.desktop.scales.borrow_mut() = vec![1.0, 1.25];
    setup
        .desktop
        .shell
        .0
        .lock()
        .expect("fake")
        .icons
        .insert(mail(), solid_icon(40));

    setup.popup.prepare();
    for _ in 0..6 {
        mock_elapsed_time(Duration::from_millis(30));
        settle(&setup.desktop);
    }
    {
        let cache = setup.popup.inner().icons.borrow();
        // Tile icon size for 6-or-fewer layout is 40 logical px -> 40 px @ 100%, 50 px @ 125%.
        assert!(cache.contains_key(&(mail(), 40)), "100% icon prewarmed");
        assert!(cache.contains_key(&(mail(), 50)), "125% icon prewarmed");
    }

    // Opening at 125% finds the prewarmed mail icon already cached and does not ask for it again.
    let mail_loads = || {
        setup
            .desktop
            .shell
            .0
            .lock()
            .expect("fake")
            .loaded
            .iter()
            .filter(|t| **t == mail())
            .count()
    };
    let before = mail_loads();
    let mut screen = setup.desktop.screen.get();
    screen.scale = 1.25;
    setup.desktop.screen.set(screen);
    setup.show();
    let after = mail_loads();
    assert_eq!(
        after, before,
        "already-prewarmed mail icon should not be reloaded on open"
    );
}

fn send_key_no_settle(setup: &Setup, key: Key) {
    let text: slint::SharedString = key.into();
    let window = setup.ui();
    window
        .window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    if setup.popup.is_open() {
        window
            .window()
            .dispatch_event(WindowEvent::KeyReleased { text });
    }
}

fn send_signal_no_settle(setup: &Setup, signal: Signal) {
    let call = setup.desktop.signal.borrow().clone().expect("presented");
    call(signal);
}

#[test]
fn edit_close_reopen_edit_with_held_saves_keeps_both_edits() {
    let setup = Setup::open(Some(LOOSE));
    assert_eq!(setup.shown().len(), 5);
    setup.key(Key::DownArrow);
    assert!(setup.desktop.jobs.borrow().is_empty());

    // Edit 1 (remove first item, pick-color) while holding all worker jobs back.
    send_key_no_settle(&setup, Key::Delete);
    assert_eq!(setup.shown().len(), 4);
    assert!(setup.popup.inner().has_save_in_flight());
    assert!(
        !setup.desktop.jobs.borrow().is_empty(),
        "save job must be held back"
    );
    assert_eq!(
        setup.file().as_deref(),
        Some(LOOSE),
        "file on disk is still untouched while save job is held"
    );

    // Close and reopen while Edit 1's save job has not run yet.
    setup.popup.close();
    assert!(!setup.popup.is_open());
    setup.popup.toggle(Instant::now());
    send_signal_no_settle(&setup, Signal::Focused(7));
    assert!(setup.popup.is_open());
    assert_eq!(
        setup.shown().len(),
        4,
        "reopened popup must show Edit 1 immediately from cache"
    );
    assert!(
        !setup.shown()[0].starts_with("Pick a color"),
        "Edit 1 must not be reverted: {:?}",
        setup.shown()
    );

    // Edit 2 (remove the next item, awake-toggle) while Edit 1's save is still held.
    send_key_no_settle(&setup, Key::DownArrow);
    send_key_no_settle(&setup, Key::Delete);
    assert_eq!(setup.shown().len(), 3);

    // Release all held worker jobs and UI callbacks.
    setup.settle();
    assert!(!setup.popup.inner().has_save_in_flight());
    let file = setup.file().expect("layout file");
    assert!(
        !file.contains("pick-color"),
        "Edit 1 missing from file: {file}"
    );
    assert!(
        !file.contains("awake-toggle"),
        "Edit 2 missing from file: {file}"
    );
    assert!(
        file.contains("Contoso.Mail"),
        "remaining items kept: {file}"
    );

    // Closing and reopening again still shows the 3 remaining items cleanly.
    setup.popup.close();
    setup.settle();
    setup.show();
    assert_eq!(setup.shown().len(), 3);
}

#[test]
fn late_older_save_does_not_overwrite_newer_cached_board() {
    let setup = Setup::open(Some(LOOSE));
    setup.key(Key::DownArrow);

    // Edit 1 (remove pick-color): run worker jobs so Save 1 writes to disk and queues its
    // UI completion callback, but do NOT deliver posted UI callbacks yet.
    send_key_no_settle(&setup, Key::Delete);
    while let Some(job) = setup.desktop.jobs.borrow_mut().pop_front() {
        job();
    }
    let after_first = setup.file().expect("file after save 1");
    assert!(!after_first.contains("pick-color"));
    assert!(after_first.contains("awake-toggle"));
    assert!(
        !setup.desktop.posted.lock().expect("posted").is_empty(),
        "save 1 completion must still be pending on UI queue"
    );

    // Close, reopen, and make Edit 2 (remove awake-toggle) before Save 1's callback lands.
    setup.popup.close();
    setup.popup.toggle(Instant::now());
    send_signal_no_settle(&setup, Signal::Focused(7));
    send_key_no_settle(&setup, Key::DownArrow);
    send_key_no_settle(&setup, Key::Delete);
    assert_eq!(setup.shown().len(), 3);

    // Drain Save 1's late UI completion callbacks BEFORE Save 2's worker job runs.
    while let Some(posted) = setup.desktop.posted.lock().expect("posted").pop_front() {
        posted();
    }
    {
        let cached = setup.popup.inner().cached.borrow();
        let cached = cached.as_ref().expect("cached layout still present");
        let count: usize = cached.board.groups.iter().map(|g| g.items.len()).sum();
        assert_eq!(
            count, 3,
            "late Save 1 must not overwrite newer cached board"
        );
        assert!(
            cached.stamp.is_none(),
            "late Save 1 must not stamp a newer unsaved cached board"
        );
    }

    // Now let Save 2 finish and verify both edits are on disk and cached with a fresh stamp.
    setup.settle();
    assert!(!setup.popup.inner().has_save_in_flight());
    let final_file = setup.file().expect("final file");
    assert!(!final_file.contains("pick-color"));
    assert!(!final_file.contains("awake-toggle"));
    let cached = setup.popup.inner().cached.borrow();
    assert!(cached.as_ref().and_then(|c| c.stamp).is_some());
}

#[test]
fn failed_save_drops_cached_layout_so_reopen_reads_file() {
    let setup = Setup::open(Some(LOOSE));
    setup.key(Key::DownArrow);

    // Block saving by placing a directory at the backup file path.
    let blocked = setup.folder.path().join("quick-access.toml.bak");
    std::fs::create_dir(&blocked).expect("blocking dir");

    // Edit while holding the save job back, then close before releasing it.
    send_key_no_settle(&setup, Key::Delete);
    assert_eq!(setup.shown().len(), 4);
    setup.popup.close();
    assert!(!setup.popup.is_open());

    // Release the held save job: it fails, notifies the host, and drops the cached layout.
    setup.settle();
    assert!(!setup.popup.inner().has_save_in_flight());
    assert!(
        setup.popup.inner().cached.borrow().is_none(),
        "failed save must drop cached layout"
    );
    assert!(
        setup
            .lines()
            .iter()
            .any(|line| line.contains("Couldn't save your layout.")),
        "host notified of failed save: {:?}",
        setup.lines()
    );
    assert_eq!(setup.file().as_deref(), Some(LOOSE));

    // Reopening reads the unchanged file from disk (all 5 items).
    std::fs::remove_dir(&blocked).expect("cleanup");
    setup.show();
    assert_eq!(setup.shown().len(), 5);
}
