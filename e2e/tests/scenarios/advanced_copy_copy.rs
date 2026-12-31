//! AP-13 and AP-15: the copy commands that copy nothing. Those that copy are in `history_copy`.

use std::process::{Command, Stdio};
use std::time::Duration;

use e2e::{App, wait_for, wait_until};
use tt_win::clipboard::{Item, sequence_number};
use tt_win::test_support::{ChildProcess, EditKind, find_window};

use crate::advanced_copy::*;

#[test]
#[ignore = "uses the real desktop"]
fn ap13_nothing_selected_leaves_the_clipboard() {
    let Some(bench) = Bench::new("AP-13") else {
        return;
    };
    let app = App::launch("AP-13", &settings("copy_timeout_ms = 500\n"));
    let target = bench.target(EditKind::Edit);
    put(vec![Item::Text("precious".into()), html("<b>precious</b>")]);
    target.set_text("unselected");
    target.select_none();
    let sequence = sequence_number();
    for key in [APPEND, COPY_JOINED] {
        bench.hotkey_in(&target, key);
        wait_notice(&app, "No text selected.");
        assert_untouched(sequence);
        assert_eq!(target.text(), "unselected");
        // the next notice must be told apart from this one
        wait_until("the notice to leave", || {
            e2e::windows_of(app.pid())
                .iter()
                .all(|window| window.title() != "TinyToys notice")
        });
    }
}

#[test]
#[ignore = "uses the real desktop"]
fn ap15_copy_commands_leave_a_terminal_alone() {
    let Some(bench) = Bench::new("AP-15") else {
        return;
    };
    let app = App::launch("AP-15", &settings(""));
    let title = format!("tt-ap15-{}", std::process::id());
    let run = format!("title {title} & ping -n 90 127.0.0.1 >nul");
    // `start` gives conhost handles of its own: started straight from the test, it often exits
    // without ever opening a window
    let mut command = Command::new("cmd.exe");
    command.args(["/d", "/c", "start", "/wait", "", "conhost.exe"]);
    command.args(["cmd.exe", "/d", "/c", &run]);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let console = ChildProcess::spawn(&mut command).expect("console");
    let window = wait_for("the console window", || find_window(&console, &title));
    assert!(
        window.is_console(),
        "not a console window: {}",
        window.class_name()
    );
    put(vec![Item::Text("precious".into())]);
    let sequence = sequence_number();
    // input first, the message last: a missing notice must not hide what was sent
    for key in [APPEND, COPY_JOINED] {
        wait_until("the console in front", || window.activate());
        bench.hotkey(&window, key);
        // Ctrl+C would have ended the command and with it the window
        let_pass(Duration::from_secs(2));
        assert_untouched(sequence);
        assert!(window.is_valid(), "the running program was interrupted");
    }
    wait_until("the console in front", || window.activate());
    bench.hotkey(&window, APPEND);
    wait_notice(&app, "Copy commands don't work in terminals.");
}
