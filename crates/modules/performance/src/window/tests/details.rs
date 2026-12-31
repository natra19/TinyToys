//! The details panel and what its buttons and the menu ask of the engine.

use i_slint_backend_testing::ElementQuery;
use slint::platform::Key;
use tt_core::perf::{Priority, ProcessDetails};

use crate::engine::Event;
use crate::window::fake::*;

fn details() -> ProcessDetails {
    ProcessDetails {
        command_line: Ok("builder.exe --sample".to_owned()),
        priority: Ok(Priority::Normal),
        efficiency_mode: Ok(false),
    }
}

fn start() -> Rig {
    let rig = Rig::testing();
    rig.fill();
    rig.click("proc-row-7344");
    rig
}

#[test]
fn enter_opens_the_details_and_escape_closes_them() {
    let rig = start();
    rig.key(Key::Return);
    assert!(rig.calls().contains(&Call::Details(identity(7344))));
    rig.event(Event::Details(identity(7344), Ok(details())));
    assert!(rig.find("proc-copy-path").is_some());
    rig.click("proc-copy-path");
    rig.click("proc-copy-command");
    let copies: Vec<Call> = rig
        .calls()
        .into_iter()
        .filter(|c| matches!(c, Call::Copy(_)))
        .collect();
    assert_eq!(
        copies,
        [
            Call::Copy(r"C:\Program Files\Sample\builder.exe".to_owned()),
            Call::Copy("builder.exe --sample".to_owned())
        ]
    );
    rig.key(Key::Escape);
    assert!(rig.find("proc-details").is_none());
    assert_eq!(rig.closed.get(), 0);
}

#[test]
fn the_menu_sets_priority_and_efficiency_after_the_details_arrive() {
    let rig = start();
    rig.press(&[Key::Shift], Key::F10);
    assert_eq!(rig.element("menu-eco").accessible_enabled(), Some(false));
    rig.event(Event::Details(identity(7344), Ok(details())));
    assert_eq!(rig.element("menu-eco").accessible_enabled(), Some(true));
    rig.click("menu-eco");
    assert!(
        rig.calls()
            .contains(&Call::Efficiency(identity(7344), true))
    );
    rig.press(&[Key::Shift], Key::F10);
    rig.click("menu-priority");
    rig.click("menu-prio-high");
    assert!(
        rig.calls()
            .contains(&Call::Priority(identity(7344), Priority::High))
    );
}

#[test]
fn copy_command_line_waits_for_the_details() {
    let rig = start();
    rig.press(&[Key::Shift], Key::F10);
    rig.click("menu-copy-command");
    assert!(!rig.calls().iter().any(|c| matches!(c, Call::Copy(_))));
    rig.event(Event::Details(identity(7344), Ok(details())));
    assert!(
        rig.calls()
            .contains(&Call::Copy("builder.exe --sample".to_owned()))
    );
}

#[test]
fn a_failed_change_and_a_locked_clipboard_are_told() {
    let rig = start();
    rig.event(Event::Changed(
        identity(7344),
        Err(crate::engine::Blocked::Failed),
    ));
    assert_eq!(
        rig.window.ui().get_toast(),
        "Couldn't change Sample Builder."
    );
    rig.event(Event::Copied(false));
    assert_eq!(rig.window.ui().get_toast(), "Clipboard is busy. Try again.");
}

#[test]
fn a_process_that_is_not_read_yet_is_not_called_protected() {
    let rig = Rig::testing();
    for tick in [1, 2] {
        let mut read = list(&processes(), tick);
        read.facts.remove(&identity(7344));
        rig.processes(read);
    }
    rig.click("proc-row-7344");
    rig.key(Key::Return);
    let said = |text: &str| {
        ElementQuery::from_root(rig.window.ui())
            .match_predicate({
                let text = text.to_owned();
                move |e| {
                    e.accessible_label()
                        .is_some_and(|label| label.contains(text.as_str()))
                }
            })
            .find_first()
            .is_some()
    };
    assert!(said("This process has not been read yet."));
    assert!(!said("Windows protects this process."));
}
