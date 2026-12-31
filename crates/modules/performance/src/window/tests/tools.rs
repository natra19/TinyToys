//! Hold Ctrl to freeze, find window, `Not responding` and the core labels.

use std::time::Duration;

use i_slint_backend_testing::mock_elapsed_time;
use slint::LogicalPosition;
use slint::platform::{Key, PointerEventButton, WindowEvent};
use tt_core::perf::*;
use tt_core::settings::PerformanceTab;
use tt_win::window_at::Picked;

use crate::window::fake::*;

/// The list of `fill` one second later, with other memory numbers.
fn grown() -> ProcessList {
    let mut made = processes();
    for one in &mut made {
        one.memory += 100;
    }
    list(&made, 3)
}

fn selected_label(rig: &Rig) -> String {
    let rows = rig.window.ui();
    let data = slint::ComponentHandle::global::<crate::ui::ProcData<'_>>(rows);
    let at = data.get_selected();
    rig.rows()
        .get(usize::try_from(at).expect("a selection"))
        .cloned()
        .expect("shown")
}

fn frozen(rig: &Rig) -> bool {
    rig.find("perf-frozen").is_some()
}

fn freeze(rig: &Rig) {
    rig.window.modifiers(true, false);
    rig.settle();
}

#[test]
fn held_ctrl_keeps_what_is_shown_and_the_release_applies_the_latest() {
    let rig = Rig::testing();
    rig.fill();
    // past the browsers' group, on the 3D application
    rig.key(Key::DownArrow);
    rig.key(Key::DownArrow);
    let before = rig.rows();
    freeze(&rig);
    assert!(frozen(&rig));
    rig.processes(grown());
    assert_eq!(rig.rows(), before);
    rig.press(&[Key::Control], "c");
    let copied = rig.calls().into_iter().find_map(|c| match c {
        Call::Copy(text) => Some(text),
        _ => None,
    });
    let copied = copied.expect("copied");
    assert!(copied.contains("2.5 GB"), "the shown value: {copied}");
    rig.window.modifiers(false, false);
    rig.settle();
    assert!(!frozen(&rig));
    assert_ne!(rig.rows(), before);
}

#[test]
fn alt_gr_does_not_freeze() {
    let rig = Rig::testing();
    rig.fill();
    let before = rig.rows();
    rig.window.modifiers(true, true);
    rig.processes(grown());
    assert!(!frozen(&rig));
    assert_ne!(rig.rows(), before);
}

/// Freezes, lets a sample arrive, ends the freeze by `end` and expects the new values.
fn ends_the_freeze(end: impl FnOnce(&Rig)) {
    let rig = Rig::testing();
    rig.fill();
    let before = rig.rows();
    freeze(&rig);
    rig.processes(grown());
    assert_eq!(rig.rows(), before);
    end(&rig);
    rig.settle();
    assert!(!frozen(&rig));
    assert_ne!(rig.rows(), before);
}

#[test]
fn losing_focus_ends_the_freeze() {
    ends_the_freeze(|rig| rig.window.focused(false));
}

#[test]
fn hiding_the_window_ends_the_freeze() {
    ends_the_freeze(|rig| {
        rig.window.minimized(true);
        rig.window.minimized(false);
    });
}

#[test]
fn a_release_that_never_arrived_ends_the_freeze_at_the_next_sample() {
    ends_the_freeze(|rig| {
        rig.engine.1.borrow_mut().control_down = Some(false);
        rig.processes(grown());
    });
}

#[test]
fn a_shortcut_that_opens_the_picker_ends_the_freeze() {
    ends_the_freeze(|rig| rig.press(&[Key::Control], "o"));
}

#[test]
fn pausing_while_frozen_keeps_the_shown_view() {
    let rig = Rig::testing();
    rig.fill();
    let before = rig.rows();
    freeze(&rig);
    rig.processes(grown());
    rig.press(&[Key::Control], "p");
    rig.window.modifiers(false, false);
    rig.settle();
    assert_eq!(rig.rows(), before);
}

#[test]
fn a_frozen_performance_view_keeps_its_values_and_the_graphs_get_every_sample() {
    let rig = Rig::testing_with(Options {
        tab: PerformanceTab::Performance,
        ..Options::default()
    });
    rig.devices(devices(1));
    let value = || rig.element("perf-graph-cpu").accessible_value();
    let before = value();
    freeze(&rig);
    for step in 2..6 {
        rig.devices(devices(step));
    }
    assert_eq!(value(), before);
    rig.window.modifiers(false, false);
    rig.settle();
    assert_ne!(value(), before);
    // the highest of all samples, not only of the last one
    let highest = (1..6).map(|s| wave(s, 0) * 100.0).fold(0.0, f32::max);
    let spoken = value().expect("spoken");
    assert!(
        spoken.contains(&format!("highest {highest:.0} %")),
        "{spoken}"
    );
}

fn countdown(rig: &Rig) {
    rig.press(&[Key::Control, Key::Shift], "F");
}

fn run_out(rig: &Rig) {
    for _ in 0..6 {
        mock_elapsed_time(Duration::from_secs(1));
    }
    rig.settle();
}

fn in_front(rig: &Rig, picked: Picked) {
    rig.engine.1.borrow_mut().in_front = Some(picked);
}

fn window_of(pid: u32) -> Picked {
    Picked::Window { window: 1, pid }
}

fn toast(rig: &Rig) -> String {
    rig.window.ui().get_toast().to_string()
}

#[test]
fn the_countdown_selects_the_process_in_front_and_clears_the_filter() {
    let rig = Rig::testing();
    rig.fill();
    rig.press(&[Key::Control], "f");
    rig.press(&[], "zzz");
    rig.click("proc-filter-background");
    in_front(&rig, window_of(9104));
    countdown(&rig);
    let button = rig.label("proc-find-window");
    assert!(button.starts_with("Switch to the window… "), "{button}");
    assert!(rig.find("proc-end").is_none());
    assert!(rig.find("proc-details-button").is_none());
    run_out(&rig);
    assert_eq!(rig.label("proc-find-window"), "Find window");
    assert!(rig.find("proc-end").is_some());
    // the member of the group, which is now open
    assert!(selected_label(&rig).contains("PID 9104"));
    let search = rig.element("proc-search").accessible_value();
    assert_eq!(search.as_deref(), Some(""));
}

#[test]
fn escape_cancels_the_countdown() {
    let rig = Rig::testing();
    rig.fill();
    in_front(&rig, window_of(10236));
    countdown(&rig);
    rig.key(Key::Escape);
    run_out(&rig);
    assert_eq!(rig.label("proc-find-window"), "Find window");
    assert!(rig.window.ui().get_toast().is_empty());
}

#[test]
fn each_failure_says_why() {
    let cases = [
        (Picked::Nothing, "No window there."),
        (
            Picked::Ghost,
            "That window is not responding. Look for \"Not responding\" in the list.",
        ),
    ];
    let rig = Rig::testing();
    rig.fill();
    for (picked, text) in cases {
        in_front(&rig, picked);
        countdown(&rig);
        run_out(&rig);
        assert_eq!(toast(&rig), text);
    }
    // a PID no list has
    in_front(&rig, window_of(5555));
    countdown(&rig);
    run_out(&rig);
    assert!(rig.calls().contains(&Call::SampleNow));
    rig.processes(list(&processes(), 3));
    assert_eq!(toast(&rig), "That process already ended.");
}

#[test]
fn a_drag_selects_the_window_under_the_release() {
    let rig = Rig::testing();
    rig.fill();
    rig.engine.1.borrow_mut().at_pointer = Some(window_of(10236));
    let button = rig.element("proc-find-window");
    let (at, size) = (button.absolute_position(), button.size());
    let position = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    let window = slint::ComponentHandle::window(rig.window.ui());
    let left = PointerEventButton::Left;
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed {
        position,
        button: left,
    });
    rig.settle();
    let data = slint::ComponentHandle::global::<crate::ui::ProcData<'_>>(rig.window.ui());
    assert_eq!(data.get_find_hint(), "Release over a window. Esc cancels.");
    let outside = LogicalPosition::new(-200.0, 900.0);
    window.dispatch_event(WindowEvent::PointerMoved { position: outside });
    window.dispatch_event(WindowEvent::PointerReleased {
        position: outside,
        button: left,
    });
    rig.settle();
    assert_eq!(data.get_find_hint(), "");
    assert!(selected_label(&rig).starts_with("Sample Writer"));
}

fn hung(pid: u32) -> ProcessList {
    let mut read = list(&processes(), 3);
    for record in &mut read.processes {
        record.not_responding = record.identity.pid == pid;
    }
    read
}

#[test]
fn a_hung_window_marks_its_process_and_group_until_it_answers() {
    let rig = Rig::testing();
    rig.fill();
    rig.processes(hung(9104));
    let group = rig
        .rows()
        .into_iter()
        .find(|r| r.starts_with("Sample Browser"));
    let group = group.expect("group");
    assert!(
        group.starts_with("Sample Browser (3) · Not responding"),
        "{group}"
    );
    rig.click(&rig_group(&rig));
    rig.key(Key::RightArrow);
    let marked = rig
        .rows()
        .into_iter()
        .filter(|r| r.contains("Not responding"));
    assert_eq!(marked.count(), 2, "the group and the hung member");
    rig.processes(list(&processes(), 4));
    assert!(!rig.rows().iter().any(|r| r.contains("Not responding")));
}

/// The id of the browsers' group row.
fn rig_group(rig: &Rig) -> String {
    let found = i_slint_backend_testing::ElementQuery::from_root(rig.window.ui())
        .match_predicate(|e| {
            e.accessible_id()
                .is_some_and(|id| id.starts_with("proc-group-"))
        })
        .find_first()
        .expect("a group");
    found.accessible_id().expect("id").to_string()
}

#[test]
fn details_say_the_status() {
    let rig = Rig::testing();
    rig.fill();
    rig.processes(hung(10236));
    rig.click("proc-row-10236");
    rig.key(Key::Return);
    let status = |value: &str| {
        let label = format!("Status: {value}");
        i_slint_backend_testing::ElementQuery::from_root(rig.window.ui())
            .match_predicate(move |e| e.accessible_label().is_some_and(|l| l == label.as_str()))
            .find_first()
            .is_some()
    };
    assert!(status("Not responding"));
    rig.processes(list(&processes(), 4));
    assert!(status("Running"));
}

fn hybrid(processors: usize) -> Options {
    let classes = CoreClasses {
        processors: (0..processors)
            .map(|at| LogicalProcessor {
                group: 0,
                number: at as u8,
                class: if at < 4 {
                    CoreClass::Performance
                } else {
                    CoreClass::Efficiency
                },
            })
            .collect(),
        performance_cores: 2,
        efficiency_cores: 8,
    };
    Options {
        tab: PerformanceTab::Performance,
        core_classes: Some(classes),
        ..Options::default()
    }
}

fn per_core(rig: &Rig) {
    rig.devices(devices(1));
    rig.click("perf-per-core");
}

#[test]
fn a_hybrid_processor_labels_its_cores() {
    let rig = Rig::testing_with(hybrid(12));
    per_core(&rig);
    assert_eq!(rig.label("perf-graph-cpu-core-0"), "CPU 0 · P-core");
    assert_eq!(rig.label("perf-graph-cpu-core-4"), "CPU 4 · E-core");
    assert_eq!(rig.label("perf-value-cores"), "Cores: 2 P-cores, 8 E-cores");
    rig.resize(720, 480);
    assert_eq!(
        rig.label("perf-graph-cpu-core-0"),
        "CPU 0 · P-core",
        "long form"
    );
}

#[test]
fn no_labels_with_one_class_or_lists_that_do_not_match() {
    let rig = Rig::testing_with(hybrid(16));
    per_core(&rig);
    assert_eq!(rig.label("perf-graph-cpu-core-0"), "CPU 0");
    drop(rig);
    let rig = Rig::testing_with(Options {
        tab: PerformanceTab::Performance,
        ..Options::default()
    });
    per_core(&rig);
    assert_eq!(rig.label("perf-graph-cpu-core-0"), "CPU 0");
    assert!(rig.find("perf-value-cores").is_none());
}
