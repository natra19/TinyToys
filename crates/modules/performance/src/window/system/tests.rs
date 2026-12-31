//! The System info tab against a fake engine, with made-up sections.

use i_slint_backend_testing::ElementQuery;
use slint::platform::Key;
use tt_core::perf::system::*;
use tt_core::settings::PerformanceTab;

use crate::engine::Event;
use crate::system::samples::{SENTINEL, section, vendor_disk};
use crate::window::fake::*;

fn open() -> Rig {
    Rig::testing_with(Options {
        tab: PerformanceTab::System,
        ..Options::default()
    })
}

fn loads(rig: &Rig) -> Vec<(u64, Vec<SectionId>)> {
    let calls = rig.calls();
    let loads = calls.into_iter().filter_map(|call| match call {
        Call::LoadSections(generation, ids) => Some((generation, ids)),
        _ => None,
    });
    loads.collect()
}

fn generation(rig: &Rig) -> u64 {
    loads(rig).last().expect("asked").0
}

fn answer(rig: &Rig, data: Section) {
    let generation = generation(rig);
    rig.event(Event::Section(generation, data.id(), Ok(data)));
}

fn answer_all(rig: &Rig) {
    for id in SectionId::ALL {
        answer(rig, section(id));
    }
}

fn fail(rig: &Rig, id: SectionId) {
    let failed = Err(SystemError::Malformed);
    rig.event(Event::Section(generation(rig), id, failed));
}

/// The labels of everything with this id.
fn labels(rig: &Rig, id: &str) -> Vec<String> {
    let wanted = id.to_owned();
    ElementQuery::from_root(rig.window.ui())
        .match_predicate(move |e| e.accessible_id().is_some_and(|i| i == wanted.as_str()))
        .find_all()
        .into_iter()
        .map(|e| e.accessible_label().unwrap_or_default().to_string())
        .collect()
}

fn selected(rig: &Rig, id: &str) -> bool {
    rig.element(id).accessible_item_selected() == Some(true)
}

fn heading(rig: &Rig) -> String {
    rig.label("sys-heading")
}

fn copied(rig: &Rig) -> String {
    let calls = rig.calls();
    let text = calls.into_iter().rev().find_map(|call| match call {
        Call::Copy(text) => Some(text),
        _ => None,
    });
    text.expect("copied")
}

#[test]
fn nothing_loads_before_the_tab_and_it_loads_once() {
    let rig = Rig::testing();
    assert!(loads(&rig).is_empty());
    rig.press(&[Key::Control], "3");
    assert_eq!(loads(&rig), [(1, SectionId::ALL.to_vec())]);
    assert_eq!(
        rig.host.settings.borrow().performance.last_tab,
        PerformanceTab::System
    );
    assert!(rig.last_demand().is_nothing());
    rig.press(&[Key::Control], "1");
    rig.press(&[Key::Control], "3");
    assert_eq!(loads(&rig).len(), 1);
}

#[test]
fn the_tab_keys_go_both_ways() {
    let rig = Rig::testing();
    let tab = |rig: &Rig| rig.host.settings.borrow().performance.last_tab;
    rig.press(&[Key::Control, Key::Shift], Key::Tab);
    assert_eq!(tab(&rig), PerformanceTab::Connections);
    rig.press(&[Key::Control], Key::Tab);
    assert_eq!(tab(&rig), PerformanceTab::Processes);
    rig.press(&[Key::Control], "2");
    rig.press(&[Key::Control], Key::Tab);
    assert_eq!(tab(&rig), PerformanceTab::System);
    rig.click("perf-tab-processes");
    rig.click("perf-tab-system");
    assert_eq!(tab(&rig), PerformanceTab::System);
}

#[test]
fn the_overview_is_the_first_page() {
    let rig = open();
    assert_eq!(loads(&rig).len(), 1);
    assert!(selected(&rig, "sys-nav-overview"));
    assert_eq!(heading(&rig), "This PC");
    assert_eq!(rig.label("sys-tile-2"), "Processor: Loading...");
    answer_all(&rig);
    assert_eq!(heading(&rig), "Example Book 15");
    assert_eq!(
        rig.label("sys-tile-4"),
        "Memory: 16 GB DDR4, 2 slots, 3200 MT/s"
    );
    assert!(rig.find("sys-section-windows").is_none());
}

#[test]
fn a_tile_opens_its_page() {
    let rig = open();
    answer_all(&rig);
    rig.click("sys-tile-4");
    assert!(selected(&rig, "sys-nav-memory"));
    assert_eq!(heading(&rig), "Memory");
    assert!(labels(&rig, "sys-row-memory").contains(&"Total: 16 GB".to_owned()));
    assert!(rig.find("sys-tile-4").is_none());
    // the keyboard is on the page: the arrows do not change it
    rig.key(Key::DownArrow);
    assert_eq!(heading(&rig), "Memory");
}

#[test]
fn a_page_shows_its_section_alone_chosen_by_mouse_and_keys() {
    let rig = open();
    answer_all(&rig);
    rig.click("sys-nav-processor");
    assert!(rig.find("sys-section-processor").is_some());
    assert!(rig.find("sys-section-windows").is_none());
    rig.key(Key::DownArrow);
    assert_eq!(heading(&rig), "Motherboard");
    rig.key(Key::UpArrow);
    rig.key(Key::UpArrow);
    assert_eq!(heading(&rig), "Windows");
    rig.key(Key::End);
    assert_eq!(heading(&rig), "Problem devices");
    rig.key(Key::Home);
    assert!(selected(&rig, "sys-nav-overview"));
}

#[test]
fn the_page_is_kept_while_the_window_is_open() {
    let rig = open();
    answer_all(&rig);
    rig.click("sys-nav-bluetooth");
    rig.press(&[Key::Control], "1");
    rig.press(&[Key::Control], "3");
    assert!(selected(&rig, "sys-nav-bluetooth"));
    assert_eq!(heading(&rig), "Bluetooth");
}

#[test]
fn one_failure_leaves_the_others_and_retry_asks_again() {
    let rig = open();
    answer(&rig, section(SectionId::Windows));
    fail(&rig, SectionId::Storage);
    assert_eq!(
        rig.label("sys-tile-7"),
        "Storage: Couldn't read this section."
    );
    rig.click("sys-nav-processor");
    assert_eq!(labels(&rig, "sys-loading-processor"), ["Loading..."]);
    rig.click("sys-nav-storage");
    assert_eq!(
        labels(&rig, "sys-failed-storage"),
        ["Couldn't read this section."]
    );
    rig.clear();
    rig.click("sys-retry-storage");
    assert_eq!(loads(&rig), [(1, vec![SectionId::Storage])]);
    assert_eq!(labels(&rig, "sys-loading-storage"), ["Loading..."]);
    answer(&rig, section(SectionId::Storage));
    assert!(labels(&rig, "sys-row-storage").contains(&"Disk 2".to_owned()));
}

#[test]
fn f5_and_refresh_load_again_and_keep_what_is_shown() {
    let rig = open();
    answer_all(&rig);
    rig.click("sys-nav-windows");
    rig.clear();
    rig.key(Key::F5);
    assert_eq!(loads(&rig), [(2, SectionId::ALL.to_vec())]);
    assert!(!labels(&rig, "sys-row-windows").is_empty());
    assert!(labels(&rig, "sys-loading-windows").is_empty());
    rig.event(Event::Section(
        1,
        SectionId::Windows,
        Err(SystemError::Malformed),
    ));
    assert!(
        labels(&rig, "sys-failed-windows").is_empty(),
        "an old answer"
    );
    rig.click("sys-refresh");
    assert_eq!(generation(&rig), 3);
}

#[test]
fn missing_values_are_one_quiet_line() {
    let rig = open();
    answer_all(&rig);
    rig.click("sys-nav-windows");
    assert_eq!(
        labels(&rig, "sys-missing-windows"),
        ["Not reported: Secure Boot."]
    );
    let rows = labels(&rig, "sys-row-windows");
    assert!(rows.iter().all(|row| !row.contains("Not available")));
}

#[test]
fn a_vendor_disk_is_said_once_and_turned_on_after_the_question() {
    let rig = open();
    answer_all(&rig);
    answer(
        &rig,
        Section::Storage(StorageInfo {
            disks: vec![vendor_disk(), vendor_disk()],
        }),
    );
    assert!(
        rig.find("sys-turn-on").is_none(),
        "only on the Storage page"
    );
    rig.click("sys-nav-storage");
    assert_eq!(labels(&rig, "sys-vendor-note").len(), 1);
    rig.clear();
    rig.click("sys-turn-on");
    assert!(rig.calls().is_empty(), "asked first");
    // Esc answers no
    rig.key(Key::Escape);
    assert!(!rig.host.settings.borrow().performance.vendor_disk_queries);
    rig.click("sys-turn-on");
    rig.click("dlg-confirm");
    assert!(rig.host.settings.borrow().performance.vendor_disk_queries);
    assert!(rig.calls().contains(&Call::VendorDisks(true)));
    assert_eq!(loads(&rig), [(1, vec![SectionId::Storage])]);
}

#[test]
fn battery_is_hidden_without_one_and_device_manager_needs_problems() {
    let rig = open();
    answer_all(&rig);
    rig.click("sys-nav-battery");
    answer(
        &rig,
        Section::Battery(BatteryInfo {
            batteries: vec![],
            charge_percent: Ok(0.0),
            power: Ok(BatteryPower::PluggedIn),
        }),
    );
    assert!(rig.find("sys-nav-battery").is_none());
    assert!(selected(&rig, "sys-nav-overview"), "its page is gone");
    rig.click("sys-nav-problem-devices");
    rig.click("sys-devmgr");
    assert!(rig.calls().contains(&Call::DeviceManager));
    let none = ProblemDevicesInfo { devices: vec![] };
    answer(&rig, Section::ProblemDevices(none));
    assert!(rig.find("sys-devmgr").is_none());
    assert_eq!(
        labels(&rig, "sys-row-problem-devices"),
        ["No problems found."]
    );
}

#[test]
fn copy_takes_the_page_or_everything() {
    let rig = open();
    answer_all(&rig);
    rig.click("sys-copy-overview");
    assert!(copied(&rig).starts_with("## Overview"));
    rig.click("sys-copy-all");
    let all = copied(&rig);
    assert!(all.starts_with("## Windows") && all.contains("## Audio"));
    assert!(!all.contains(SENTINEL));
    rig.event(Event::Copied(true));
    assert_eq!(rig.window.ui().get_toast(), "System info copied");
    rig.click("sys-nav-processor");
    rig.click("sys-copy-processor");
    assert!(copied(&rig).starts_with("## Processor"));
    rig.event(Event::Copied(false));
    assert_eq!(rig.window.ui().get_toast(), "Clipboard is busy. Try again.");
    rig.clear();
    rig.press(&[Key::Control], "c");
    assert_eq!(copied(&rig), all);
}

#[test]
fn the_keys_of_the_page_scroll_and_an_update_keeps_the_place() {
    let rig = open();
    answer_all(&rig);
    rig.resize(720, 480);
    rig.click("sys-nav-storage");
    let top = |rig: &Rig| rig.element("sys-section-storage").absolute_position().y;
    let start = top(&rig);
    // from the list: Page Down scrolls the page
    rig.key(Key::PageDown);
    let moved = top(&rig);
    assert!(moved < start);
    answer(&rig, section(SectionId::Cooling));
    assert_eq!(top(&rig), moved);
    rig.key(Key::PageUp);
    assert_eq!(top(&rig), start);
    // Tab goes to Copy, then into the page
    rig.key(Key::Tab);
    rig.key(Key::Tab);
    rig.key(Key::DownArrow);
    assert!(top(&rig) < start, "the page has the keyboard");
    assert_eq!(heading(&rig), "Storage");
}

#[test]
fn a_narrow_window_keeps_the_page_list() {
    let rig = open();
    rig.resize(720, 480);
    answer_all(&rig);
    assert!(rig.find("sys-nav-overview").is_some());
}

#[test]
fn every_control_has_its_id_and_a_label() {
    let rig = open();
    rig.resize(960, 3000);
    answer_all(&rig);
    let mut ids = vec![
        "perf-tab-system".to_owned(),
        "sys-refresh".to_owned(),
        "sys-copy-all".to_owned(),
        "sys-copy-overview".to_owned(),
        "sys-page".to_owned(),
        "sys-sections".to_owned(),
        "sys-nav-overview".to_owned(),
    ];
    ids.extend(SectionId::ALL.map(|id| format!("sys-nav-{}", id.id())));
    for id in ids {
        assert!(!rig.label(&id).is_empty(), "{id}");
    }
    for id in SectionId::ALL {
        rig.click(&format!("sys-nav-{}", id.id()));
        for kind in ["section", "copy"] {
            let wanted = format!("sys-{kind}-{}", id.id());
            assert!(!rig.label(&wanted).is_empty(), "{wanted}");
        }
    }
}

#[test]
fn f5_keeps_working_after_it_removed_the_focused_retry() {
    let rig = open();
    fail(&rig, SectionId::Storage);
    rig.click("sys-nav-storage");
    // from the list: Copy, then Retry
    rig.key(Key::Tab);
    rig.key(Key::Tab);
    rig.clear();
    rig.key(Key::F5);
    rig.key(Key::F5);
    assert_eq!(loads(&rig).len(), 2);
}

#[test]
fn allowing_vendor_disks_reads_storage_again() {
    let rig = open();
    rig.clear();
    let mut stored = rig.host.settings.borrow().performance.clone();
    stored.last_tab = PerformanceTab::System;
    stored.vendor_disk_queries = true;
    rig.window.settings_changed(&stored);
    assert!(rig.calls().contains(&Call::VendorDisks(true)));
    let asked: Vec<_> = loads(&rig).into_iter().map(|load| load.1).collect();
    assert_eq!(asked, [vec![SectionId::Storage]]);
    // the same setting again asks for nothing
    rig.clear();
    rig.window.settings_changed(&stored);
    assert!(loads(&rig).is_empty());
}
