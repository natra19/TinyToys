//! One test per finding of the whole-diff review.

use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};
use tt_core::perf::{Priority, ProcessDetails};

use crate::engine::{Blocked, EndRequest, Event};
use crate::rules::PROCESS_GONE;
use crate::window::fake::*;

fn start() -> Rig {
    let rig = Rig::testing();
    rig.fill();
    rig.click("proc-row-7344");
    rig
}

fn with_details() -> Rig {
    let rig = start();
    rig.key(Key::Return);
    let details = ProcessDetails {
        command_line: Ok("builder.exe --sample".to_owned()),
        priority: Ok(Priority::Normal),
        efficiency_mode: Ok(false),
    };
    rig.event(Event::Details(identity(7344), Ok(details)));
    rig
}

fn without(pid: u32) -> Vec<Made> {
    processes().into_iter().filter(|m| m.pid != pid).collect()
}

fn toast(rig: &Rig) -> String {
    rig.window.ui().get_toast().to_string()
}

/// Presses on the element, lets a sample arrive, releases.
fn click_across_a_sample(rig: &Rig, id: &str) {
    let element = rig.element(id);
    let (at, size) = (element.absolute_position(), element.size());
    let position = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    let button = PointerEventButton::Left;
    let window = rig.window.ui().window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    rig.settle();
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    rig.processes(list(&processes(), 3));
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
    rig.settle();
}

#[test]
fn window_keys_work_after_a_sample_with_the_focus_in_the_panel() {
    for tabs in 1..12 {
        let rig = with_details();
        for _ in 0..tabs {
            rig.key(Key::Tab);
        }
        rig.processes(list(&processes(), 3));
        rig.press(&[Key::Control], "w");
        assert_eq!(rig.closed.get(), 1, "{tabs} tabs");
    }
}

#[test]
fn the_list_takes_the_keyboard_when_the_panel_goes_with_its_process() {
    for tabs in 1..12 {
        let rig = with_details();
        for _ in 0..tabs {
            rig.key(Key::Tab);
        }
        rig.processes(list(&without(7344), 3));
        assert!(rig.find("proc-details").is_none());
        rig.press(&[Key::Control], "w");
        assert_eq!(rig.closed.get(), 1, "{tabs} tabs");
    }
}

#[test]
fn escape_is_not_eaten_by_a_panel_that_is_gone() {
    let rig = Rig::testing();
    rig.fill();
    rig.press(&[Key::Control], "f");
    rig.press(&[], "s");
    rig.click("proc-row-7344");
    rig.key(Key::Return);
    rig.processes(list(&without(7344), 3));
    rig.key(Key::Escape);
    let filter = rig.element("proc-search").accessible_value();
    assert_eq!(filter.unwrap_or_default(), "");
}

#[test]
fn the_rail_takes_the_keyboard_when_a_focused_graph_disappears() {
    for tabs in 1..10 {
        let rig = Rig::testing();
        rig.press(&[Key::Control], "2");
        rig.devices(devices(1));
        rig.click("perf-device-gpu-1");
        rig.devices(devices(2));
        for _ in 0..tabs {
            rig.key(Key::Tab);
        }
        // a GPU that falls asleep takes its graphs with it
        let mut asleep = devices(3);
        asleep[4] = gpu(3, true);
        rig.devices(asleep);
        rig.press(&[Key::Control], "w");
        assert_eq!(rig.closed.get(), 1, "{tabs} tabs");
    }
}

#[test]
fn a_click_spanning_a_sample_still_counts() {
    let rig = start();
    rig.press(&[Key::Shift], Key::F10);
    rig.clear();
    click_across_a_sample(&rig, "menu-end");
    assert!(rig.calls().iter().any(|c| matches!(c, Call::Prepare(..))));

    let rig = with_details();
    rig.clear();
    click_across_a_sample(&rig, "proc-copy-path");
    assert!(rig.calls().iter().any(|c| matches!(c, Call::Copy(_))));
}

fn confirmed(rig: &Rig) -> EndRequest {
    rig.key(Key::Delete);
    let request = rig.calls().into_iter().rev().find_map(|c| match c {
        Call::Prepare(request, _) => Some(request),
        _ => None,
    });
    let request = request.expect("prepared");
    let target = (identity(7344), "Sample Builder".into());
    rig.event(Event::EndReady(request, vec![target]));
    rig.key(Key::Tab);
    rig.key(Key::Return);
    assert!(rig.calls().contains(&Call::Confirm(request)));
    request
}

#[test]
fn a_target_that_exited_before_the_confirm_is_reported() {
    let rig = start();
    let request = confirmed(&rig);
    rig.clear();
    rig.event(Event::EndBlocked(request, Blocked::Gone));
    assert_eq!(toast(&rig), PROCESS_GONE);
    assert!(rig.calls().contains(&Call::SampleNow));
}

#[test]
fn the_order_hold_ends_with_the_tab() {
    let rig = Rig::testing();
    rig.fill();
    let row = rig.element("proc-row-7344");
    let position = row.absolute_position();
    let position = LogicalPosition::new(position.x + 20.0, position.y + 5.0);
    let window = rig.window.ui().window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    rig.settle();
    rig.press(&[Key::Control], "2");
    rig.press(&[Key::Control], "1");
    window.dispatch_event(WindowEvent::PointerExited);
    rig.settle();
    let mut made = processes();
    made[3].cpu = 90.0;
    rig.processes(list(&made, 3));
    rig.processes(list(&made, 4));
    assert_eq!(rig.names()[0], "Sample Builder");
}

#[test]
fn the_menu_of_an_exited_process_closes_and_says_so() {
    let rig = start();
    rig.press(&[Key::Shift], Key::F10);
    rig.processes(list(&without(7344), 3));
    assert!(rig.find("menu-end").is_none());
    assert_eq!(toast(&rig), PROCESS_GONE);
    rig.press(&[Key::Control], "w");
    assert_eq!(rig.closed.get(), 1);
}

#[test]
fn a_paused_tab_without_data_says_paused() {
    let rig = Rig::testing();
    rig.press(&[Key::Control], "p");
    rig.press(&[Key::Control], "2");
    assert_eq!(rig.label("perf-message"), "Paused");
}
