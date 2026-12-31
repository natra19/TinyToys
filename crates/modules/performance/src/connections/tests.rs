use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6};
use std::time::Instant;

use tt_core::perf::{ProcessRecord, Unavailable};

use super::*;

fn v4(last: u8, port: u16) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::new(192, 0, 2, last), port))
}

fn tcp(local: SocketAddr, remote: Option<SocketAddr>, state: TcpState, pid: u32) -> Endpoint {
    Endpoint {
        protocol: Protocol::Tcp,
        local,
        remote,
        state: Some(state),
        pid,
    }
}

fn udp(local: SocketAddr, pid: u32) -> Endpoint {
    Endpoint {
        protocol: Protocol::Udp,
        local,
        remote: None,
        state: None,
        pid,
    }
}

fn processes(named: &[(u32, &str)]) -> ProcessList {
    ProcessList {
        processes: named
            .iter()
            .map(|&(pid, name)| ProcessRecord {
                identity: ProcessIdentity { pid, created: 7 },
                name: name.to_owned(),
                ..ProcessRecord::default()
            })
            .collect(),
        facts: Default::default(),
        gpu: Err(Unavailable::NotReported),
        logical_processors: 4,
    }
}

fn list(endpoints: Vec<Endpoint>) -> ConnectionList {
    let mut list = ConnectionList::default();
    let connections = Connections {
        endpoints,
        incomplete: false,
    };
    let names = processes(&[(100, "node.exe"), (200, "browser.exe"), (8080, "odd.exe")]);
    list.take(Ok(connections), Some(&names));
    list.rebuild(Instant::now());
    list
}

fn ports(list: &ConnectionList) -> Vec<u16> {
    list.shown()
        .iter()
        .map(|e| e.endpoint.local.port())
        .collect()
}

fn sample() -> ConnectionList {
    list(vec![
        tcp(v4(1, 8080), None, TcpState::Listening, 100),
        tcp(v4(1, 49000), Some(v4(9, 443)), TcpState::Established, 200),
        tcp(v4(1, 180), Some(v4(9, 8080)), TcpState::TimeWait, 0),
        udp(v4(1, 5353), 200),
        tcp(v4(1, 15264), None, TcpState::Listening, 100),
    ])
}

#[test]
fn a_number_matches_an_exact_port_or_pid_only() {
    let mut list = sample();
    list.set_filter("8080");
    list.rebuild(Instant::now());
    // the local port 8080 and the remote port 8080, nothing else
    assert_eq!(ports(&list), [180, 8080]);
    list.set_filter("200");
    list.rebuild(Instant::now());
    assert_eq!(ports(&list), [5353, 49000]);
    list.set_filter("808");
    list.rebuild(Instant::now());
    assert_eq!(list.status(), Status::NoMatch);
}

#[test]
fn other_text_is_part_of_a_name_or_an_address_ignoring_case() {
    let mut list = sample();
    list.set_filter("BROWSER");
    list.rebuild(Instant::now());
    assert_eq!(ports(&list), [5353, 49000]);
    list.set_filter("2.9");
    list.rebuild(Instant::now());
    assert_eq!(ports(&list), [180, 49000]);
}

#[test]
fn listening_shows_tcp_listeners_and_all_udp() {
    let mut list = sample();
    list.set_listening(true);
    list.rebuild(Instant::now());
    // the listeners and the UDP endpoint
    assert_eq!(ports(&list), [5353, 8080, 15264]);
}

#[test]
fn the_sort_starts_on_the_local_port_and_missing_values_go_last() {
    let mut list = sample();
    assert_eq!(ports(&list), [180, 5353, 8080, 15264, 49000]);
    list.choose_sort(Column::LocalPort);
    list.rebuild(Instant::now());
    assert_eq!(ports(&list), [49000, 15264, 8080, 5353, 180]);
    for _ in 0..2 {
        list.choose_sort(Column::Process);
        list.rebuild(Instant::now());
        // Time wait has no process and stays last
        assert_eq!(ports(&list).last(), Some(&180));
    }
}

#[test]
fn selection_and_held_order_survive_a_new_sample() {
    let mut list = sample();
    list.select(2);
    list.hold.pointer_over_list = true;
    list.choose_sort(Column::LocalPort);
    list.rebuild(Instant::now());
    let before = ports(&list);
    assert_eq!(list.selected().map(|e| e.endpoint.local.port()), Some(8080));
    let changed = vec![
        tcp(v4(1, 1), None, TcpState::Listening, 100),
        // the state changed and the PID is gone: still the same row
        tcp(v4(1, 8080), None, TcpState::CloseWait, 0),
        udp(v4(1, 5353), 200),
    ];
    list.take(
        Ok(Connections {
            endpoints: changed,
            incomplete: true,
        }),
        None,
    );
    list.rebuild(Instant::now());
    let kept: Vec<u16> = before
        .iter()
        .copied()
        .filter(|p| ports(&list).contains(p))
        .collect();
    assert_eq!(
        ports(&list)[..kept.len()],
        kept[..],
        "held rows keep their order"
    );
    assert_eq!(ports(&list).last(), Some(&1), "new rows follow");
    assert_eq!(list.selected().map(|e| e.endpoint.local.port()), Some(8080));
    assert!(list.incomplete());
}

#[test]
fn states_of_the_area() {
    let mut list = ConnectionList::default();
    assert_eq!(list.status(), Status::Loading);
    list.take(Err(Unavailable::Failed), None);
    assert_eq!(list.status(), Status::Failed);
    list.retrying();
    assert_eq!(list.status(), Status::Loading);
    list.take(Ok(Connections::default()), None);
    list.rebuild(Instant::now());
    assert_eq!(list.status(), Status::Empty);
}

#[test]
fn addresses_and_the_copied_row() {
    let scoped = SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::LOCALHOST, 53, 0, 15));
    assert_eq!(address(scoped), "::1%15");
    assert_eq!(address_and_port(scoped), "[::1%15]:53");
    assert_eq!(address_tip(v4(1, 1)), "");
    let any = SocketAddr::from((Ipv6Addr::UNSPECIFIED, 1));
    assert_eq!(address(any), "::");
    assert_eq!(address_tip(any), "All interfaces");

    let mut list = list(vec![udp(v4(1, 5353), 200)]);
    list.select(0);
    let copied = copy_text(list.selected().expect("selected"));
    let (header, row) = copied.split_once('\n').expect("two lines");
    assert!(header.starts_with("Protocol\tLocal address\t"));
    assert_eq!(row, "UDP\t192.0.2.1\t5353\t—\t—\t—\t200\tbrowser.exe");
}
