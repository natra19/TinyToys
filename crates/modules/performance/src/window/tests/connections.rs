//! The Connections tab in the window.

use std::net::{Ipv4Addr, SocketAddr};

use i_slint_backend_testing::ElementQuery;
use slint::ComponentHandle;
use slint::platform::Key;
use tt_core::perf::*;
use tt_core::settings::PerformanceTab;

use crate::engine::Event;
use crate::window::fake::*;

pub(crate) fn endpoint(port: u16, state: TcpState, pid: u32) -> Endpoint {
    let local = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let remote = (state != TcpState::Listening)
        .then(|| SocketAddr::from((Ipv4Addr::new(192, 0, 2, 80), 443)));
    Endpoint {
        protocol: Protocol::Tcp,
        local,
        remote,
        state: Some(state),
        pid,
    }
}

fn open() -> Rig {
    let rig = Rig::testing();
    rig.fill();
    rig.press(&[Key::Control], "4");
    rig
}

fn read(rig: &Rig, read: Reading<Connections>) {
    let mut plain = list(&processes(), 3);
    plain.facts.clear();
    rig.event(Event::Sample(PerfSample {
        at: rig.tick(),
        processes: Some(Ok(plain)),
        totals: None,
        devices: Vec::new(),
        connections: Some(read),
    }));
}

fn take(rig: &Rig, endpoints: Vec<Endpoint>) {
    let connections = Connections {
        endpoints,
        incomplete: false,
    };
    read(rig, Ok(connections));
}

fn some() -> Vec<Endpoint> {
    vec![
        endpoint(8080, TcpState::Listening, 10236),
        endpoint(50000, TcpState::Established, 9100),
        endpoint(50001, TcpState::TimeWait, 0),
    ]
}

/// The labels of the rows that exist, top to bottom.
fn rows(rig: &Rig) -> Vec<String> {
    let mut rows: Vec<(f32, String)> = ElementQuery::from_root(rig.window.ui())
        .match_predicate(|e| {
            e.accessible_id()
                .is_some_and(|id| id.starts_with("conn-row-"))
        })
        .find_all()
        .into_iter()
        .map(|e| {
            let label = e.accessible_label().unwrap_or_default().to_string();
            (e.absolute_position().y, label)
        })
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|r| r.1).collect()
}

fn selected(rig: &Rig) -> i32 {
    rig.window
        .ui()
        .global::<crate::ui::ConnData<'_>>()
        .get_selected()
}

#[test]
fn the_tab_demands_the_tables_and_says_each_state() {
    let rig = open();
    assert!(rig.last_demand().connections && !rig.last_demand().processes);
    assert_eq!(
        rig.host.settings.borrow().performance.last_tab,
        PerformanceTab::Connections
    );
    let message = || rig.label("conn-message");
    assert_eq!(message(), "Loading...");
    take(&rig, Vec::new());
    assert_eq!(message(), "No open ports or connections.");
    assert_eq!(rig.label("conn-count"), "0 endpoints");
    take(&rig, some());
    assert!(rig.find("conn-message").is_none());
    assert_eq!(rig.label("conn-count"), "3 endpoints");
    read(
        &rig,
        Ok(Connections {
            endpoints: some(),
            incomplete: true,
        }),
    );
    assert_eq!(rig.label("conn-partly"), "Couldn't read some connections.");
    read(&rig, Err(Unavailable::Failed));
    assert_eq!(rig.label("conn-failed"), "Couldn't read the connections.");
    rig.clear();
    rig.click("conn-retry");
    assert!(rig.calls().contains(&Call::Retry) && rig.calls().contains(&Call::SampleNow));
    assert_eq!(message(), "Loading...");
}

#[test]
fn filter_listening_and_no_match() {
    let rig = open();
    take(&rig, some());
    rig.press(&[Key::Control], "f");
    rig.press(&[], "443");
    assert_eq!(rows(&rig).len(), 2, "the remote port of two rows");
    rig.press(&[], "9");
    assert_eq!(rig.label("conn-message"), "No endpoint matches.");
    rig.key(Key::Escape);
    assert_eq!(rows(&rig).len(), 3);
    rig.click("conn-filter-listening");
    let shown = rows(&rig);
    assert_eq!(shown.len(), 1);
    assert!(
        shown[0].contains("Listening, PID 10236, writer.exe"),
        "{shown:?}"
    );
}

#[test]
fn enter_shows_the_process_on_processes_with_the_filter_cleared() {
    let rig = open();
    take(&rig, some());
    rig.key(Key::DownArrow);
    rig.press(&[Key::Control], "c");
    let copied = rig.calls().into_iter().find_map(|c| match c {
        Call::Copy(text) => Some(text),
        _ => None,
    });
    let copied = copied.expect("copied");
    assert!(copied.ends_with("TCP\t127.0.0.1\t8080\t—\t—\tListening\t10236\twriter.exe"));
    rig.key(Key::Return);
    assert_eq!(rig.window.ui().get_tab(), 0);
    let data = rig.window.ui().global::<crate::ui::ProcData<'_>>();
    let at = usize::try_from(data.get_selected()).expect("selected");
    assert!(rig.rows()[at].starts_with("Sample Writer"));
}

#[test]
fn a_member_of_a_group_is_shown_and_a_row_without_a_process_says_so() {
    let rig = open();
    take(&rig, some());
    rig.key(Key::End);
    assert_eq!(selected(&rig), 2);
    rig.key(Key::Return);
    assert_eq!(rig.window.ui().get_toast(), "That process already ended.");
    assert_eq!(rig.window.ui().get_tab(), 3);
    rig.key(Key::UpArrow);
    rig.key(Key::UpArrow);
    rig.key(Key::DownArrow);
    rig.key(Key::Return);
    assert!(
        rig.rows().iter().any(|r| r.contains("PID 9100")),
        "the group is open"
    );
}

#[test]
fn thousands_of_rows_build_only_the_visible_ones_and_keep_place_and_selection() {
    let rig = open();
    let many = |state: TcpState| -> Vec<Endpoint> {
        (0..4000)
            .map(|at| endpoint(10_000 + at, state, 0))
            .collect()
    };
    take(&rig, many(TcpState::TimeWait));
    assert!(rows(&rig).len() < 40, "{}", rows(&rig).len());
    for _ in 0..30 {
        rig.key(Key::PageDown);
    }
    let (at, shown) = (selected(&rig), rows(&rig));
    assert!(at > 300);
    take(&rig, many(TcpState::CloseWait));
    assert_eq!(selected(&rig), at);
    let after = rows(&rig);
    let ports = |rows: &[String]| -> Vec<String> {
        rows.iter()
            .map(|r| r.split(", remote").next().unwrap_or_default().to_owned())
            .collect()
    };
    assert_eq!(ports(&after), ports(&shown), "the scroll place stays");
    assert!(after[0].contains("Close wait"), "the rows changed in place");
}

#[test]
fn a_connections_sample_does_not_strip_the_names_from_processes() {
    let rig = open();
    take(&rig, some());
    rig.press(&[Key::Control], "1");
    assert!(rig.names().iter().any(|n| n == "Sample Writer"));
}
