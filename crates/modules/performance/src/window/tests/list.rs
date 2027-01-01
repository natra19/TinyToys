//! Rows: sorting, filtering, grouping, the order hold, missing values, icons and the menu.

use std::cell::Cell;
use std::rc::Rc;

use slint::platform::Key;
use slint::{ComponentHandle, FilterModel, Model};

use crate::engine::Event;
use crate::fixtures::{process_list, record};
use crate::ui::ProcData;
use crate::window::fake::*;

fn start() -> Rig {
    let rig = Rig::testing();
    rig.fill();
    rig
}

#[test]
fn rows_are_grouped_and_sorted_by_cpu() {
    let rig = start();
    let names = rig.names();
    assert_eq!(names[0], "Sample Browser (3)");
    assert!(names[1].starts_with("Sample 3D application"));
    assert!(
        rig.label("proc-status")
            .starts_with("8 processes, CPU 14 %, Memory 9.3 of 16 GB")
    );
}

#[test]
fn headers_sort_and_reverse() {
    let rig = start();
    rig.click("proc-col-name");
    let ascending = rig.names();
    assert!(ascending[0].starts_with("Sample 3D"));
    rig.click("proc-col-name");
    assert_ne!(rig.names()[0], ascending[0]);
    let description = rig.element("proc-col-name").accessible_description();
    assert_eq!(description.as_deref(), Some("Sorted, descending"));
}

#[test]
fn the_filter_and_the_scope_narrow_the_rows() {
    let rig = start();
    rig.click("proc-filter-apps");
    assert_eq!(rig.rows().len(), 3);
    rig.click("proc-filter-background");
    assert!(rig.names().contains(&"Sample Builder".to_owned()));
    assert!(!rig.names().contains(&"Sample Writer".to_owned()));
    rig.click("proc-filter-all");
    rig.click("proc-group");
    assert!(!rig.host.settings.borrow().performance.group_by_app);
    assert_eq!(rig.rows().len(), 8);
}

#[test]
fn keys_move_the_selection_and_open_groups() {
    let rig = start();
    rig.key(Key::DownArrow);
    assert!(rig.element("proc-end").accessible_enabled() == Some(true));
    let closed = rig.rows().len();
    rig.key(Key::RightArrow);
    assert_eq!(rig.rows().len(), closed + 3);
    rig.key(Key::LeftArrow);
    assert_eq!(rig.rows().len(), closed);
    rig.key(Key::Return);
    assert_eq!(rig.rows().len(), closed + 3, "Enter expands a group");
    rig.key(Key::End);
    rig.key(Key::Return);
    assert!(rig.find("proc-details").is_some(), "Enter opens details");
}

#[test]
fn a_list_key_holds_the_order_while_values_change() {
    let rig = start();
    rig.key(Key::DownArrow);
    let before = rig.names();
    let mut made = processes();
    made[3].cpu = 90.0;
    rig.processes(list(&made, 3));
    assert_eq!(rig.names(), before);
    assert!(
        rig.rows()
            .iter()
            .any(|r| r.contains("Builder") && !r.contains("CPU 0.7 %"))
    );
}

#[test]
fn missing_values_show_a_dash_with_the_reason() {
    let rig = Rig::testing();
    rig.processes(list(&processes(), 1));
    let row = rig.element("proc-row-7344");
    assert!(
        row.accessible_label()
            .is_some_and(|l| l.contains("CPU not available"))
    );
    assert_eq!(
        row.accessible_description().as_deref(),
        Some("Not available: It is measured from the next update.")
    );
    assert!(rig.label("proc-status").contains("8 processes"));
}

#[test]
fn an_unreadable_list_keeps_the_last_one_and_says_so() {
    let rig = start();
    let rows = rig.rows();
    rig.event(Event::Sample(tt_core::perf::PerfSample {
        at: rig.tick(),
        processes: Some(Err(tt_core::perf::Unavailable::Failed)),
        totals: None,
        devices: Vec::new(),
        connections: None,
    }));
    assert_eq!(rig.rows(), rows);
    assert!(rig.find("proc-stale").is_some());
}

#[test]
fn icons_are_asked_once_per_path() {
    let rig = start();
    let asked = |rig: &Rig| {
        rig.calls()
            .into_iter()
            .filter(|c| matches!(c, Call::Icon(..)))
            .count()
    };
    let first = asked(&rig);
    assert!(first >= 4);
    rig.processes(list(&processes(), 3));
    assert_eq!(asked(&rig), first);
}

#[test]
fn ctrl_c_copies_the_selected_row() {
    let rig = start();
    rig.key(Key::DownArrow);
    rig.press(&[Key::Control], "c");
    let copied = rig.calls().into_iter().find_map(|c| match c {
        Call::Copy(text) => Some(text),
        _ => None,
    });
    let text = copied.expect("copied");
    assert!(text.starts_with("Name\tPID\t"));
    assert!(text.contains("Sample Browser (3)\t\t"));
}

#[test]
fn the_menu_offers_actions_and_copies() {
    let rig = start();
    rig.click("proc-filter-background");
    rig.key(Key::DownArrow);
    rig.press(&[Key::Shift], Key::F10);
    assert!(rig.find("proc-menu").is_some());
    let identity_calls = rig.calls();
    assert!(
        identity_calls.iter().any(|c| matches!(c, Call::Details(_)))
            || rig.names()[0].contains('(')
    );
    rig.click("menu-copy");
    assert!(rig.find("proc-menu").is_none());
    assert!(rig.calls().iter().any(|c| matches!(c, Call::Copy(_))));
}

#[test]
fn refused_actions_are_disabled_with_the_reason() {
    let rig = start();
    rig.press(&[Key::Control], "f");
    rig.press(&[], "4");
    rig.click("proc-row-4");
    rig.press(&[Key::Shift], Key::F10);
    let item = rig.element("menu-end");
    assert_eq!(item.accessible_enabled(), Some(false));
    assert_eq!(
        item.accessible_description().as_deref(),
        Some("Windows needs this process. TinyToys won't end it.")
    );
    assert_eq!(rig.element("proc-end").accessible_enabled(), Some(false));
}

#[test]
fn an_unchanged_sample_changes_no_row() {
    let rig = Rig::testing();
    let list = |memory: u64| {
        let mut second = record(2, "writer.exe");
        second.private_working_set = memory;
        process_list(vec![record(1, "browser.exe"), second])
    };
    // the second sample is the first with rates
    rig.processes(list(5_000_000));
    rig.processes(list(5_000_000));

    // told about every row that is written
    let writes = Rc::new(Cell::new(0));
    let counted = writes.clone();
    let rows = rig.window.ui().global::<ProcData<'_>>().get_rows();
    let watcher = FilterModel::new(rows, move |_| {
        counted.set(counted.get() + 1);
        true
    });
    assert_eq!(watcher.row_count(), 2);
    writes.set(0);

    rig.processes(list(5_000_000));
    assert_eq!(writes.get(), 0);
    rig.processes(list(7_000_000));
    assert_eq!(writes.get(), 1);
}
