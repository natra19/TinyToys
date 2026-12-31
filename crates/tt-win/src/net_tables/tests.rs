//! Loopback sockets of this process on ports Windows picks; nothing leaves the PC.

use std::net::{TcpListener, TcpStream, UdpSocket};

use super::*;

fn mine() -> Vec<Endpoint> {
    let found = endpoints().expect("the endpoint tables");
    assert!(!found.incomplete);
    found
        .endpoints
        .into_iter()
        .filter(|e| e.pid == std::process::id())
        .collect()
}

fn check_tcp(loopback: &str) {
    let listener = TcpListener::bind(loopback).expect("listens");
    let server = listener.local_addr().expect("address");
    let client = TcpStream::connect(server).expect("connects");
    let (_accepted, peer) = listener.accept().expect("accepts");
    assert_eq!(peer, client.local_addr().expect("address"));
    let rows = mine();
    let has = |local, remote, state| {
        rows.iter().any(|e| {
            e.protocol == Protocol::Tcp
                && e.local == local
                && e.remote == remote
                && e.state == Some(state)
        })
    };
    assert!(has(server, None, TcpState::Listening));
    assert!(has(peer, Some(server), TcpState::Established));
    assert!(has(server, Some(peer), TcpState::Established));
}

fn check_udp(loopback: &str) {
    let socket = UdpSocket::bind(loopback).expect("binds");
    let local = socket.local_addr().expect("address");
    assert!(mine().iter().any(|e| e.protocol == Protocol::Udp
        && e.local == local
        && e.remote.is_none()
        && e.state.is_none()));
    drop(socket);
    assert!(
        !mine()
            .iter()
            .any(|e| e.protocol == Protocol::Udp && e.local == local)
    );
}

#[test]
fn an_ipv4_listener_and_its_connection_are_listed_with_this_pid() {
    check_tcp("127.0.0.1:0");
}

#[test]
fn an_ipv6_listener_and_its_connection_are_listed_with_this_pid() {
    check_tcp("[::1]:0");
}

#[test]
fn udp_endpoints_of_both_versions_are_listed_while_open() {
    check_udp("127.0.0.1:0");
    check_udp("[::1]:0");
}

/// A link-local address of this PC read from the table, with its decoded scope id, must be one
/// that can be bound again. This fails if the scope id is byte-swapped.
#[test]
fn a_decoded_scope_id_names_the_interface() {
    let found = endpoints().expect("the endpoint tables");
    let scoped = found.endpoints.iter().find_map(|e| match e.local {
        SocketAddr::V6(a) if a.ip().is_unicast_link_local() && a.scope_id() != 0 => Some(a),
        _ => None,
    });
    let Some(mut address) = scoped else {
        eprintln!("SKIPPED (not verified): no link-local endpoint with a scope id on this PC");
        return;
    };
    address.set_port(0);
    UdpSocket::bind(address).expect("the scope id belongs to the address");
}

#[test]
fn ports_and_addresses_are_read_in_network_order_and_the_scope_as_it_is() {
    let row = MIB_TCPROW_OWNER_PID {
        dwState: 5,
        dwLocalAddr: u32::from_ne_bytes([192, 0, 2, 1]),
        dwLocalPort: u32::from_ne_bytes([0x1F, 0x90, 0, 0]),
        dwRemoteAddr: u32::from_ne_bytes([198, 51, 100, 2]),
        dwRemotePort: u32::from_ne_bytes([0x01, 0xBB, 0xAA, 0xAA]),
        dwOwningPid: 7,
    };
    let found = from_tcp4(&row);
    assert_eq!(found.local, "192.0.2.1:8080".parse().expect("address"));
    assert_eq!(
        found.remote,
        Some("198.51.100.2:443".parse().expect("address"))
    );
    assert_eq!((found.state, found.pid), (Some(TcpState::Established), 7));

    let mut address = [0u8; 16];
    address[0] = 0xFE;
    address[1] = 0x80;
    address[15] = 1;
    let scoped = v6(address, 12, 0x5000);
    assert_eq!(scoped.to_string(), "[fe80::1%12]:80");
}

#[test]
fn every_state_has_its_value_and_a_listener_has_no_remote_end() {
    let states: Vec<TcpState> = (1..=12).map(state).collect();
    use TcpState::*;
    assert_eq!(
        states,
        [
            Closed,
            Listening,
            SynSent,
            SynReceived,
            Established,
            FinWait1,
            FinWait2,
            CloseWait,
            Closing,
            LastAck,
            TimeWait,
            Closed
        ]
    );
    let row = MIB_TCPROW_OWNER_PID {
        dwState: 2,
        dwRemoteAddr: 9,
        ..Default::default()
    };
    assert_eq!(from_tcp4(&row).remote, None);
}

#[test]
fn a_growing_table_is_read_again_and_only_a_few_times() {
    let mut calls = 0;
    let grown = read_table(|_, size| {
        calls += 1;
        if calls < 3 {
            *size = 10_000 * calls;
            ERROR_INSUFFICIENT_BUFFER.0
        } else {
            NO_ERROR.0
        }
    });
    assert!(grown.is_some_and(|b| b.len() * 4 >= 20_000));

    let mut calls = 0;
    let never = read_table(|_, size| {
        calls += 1;
        *size += 4;
        ERROR_INSUFFICIENT_BUFFER.0
    });
    assert!(never.is_none());
    assert_eq!(calls, TRIES);
    assert!(read_table(|_, _| 87).is_none());
}

#[test]
fn a_count_beyond_the_buffer_yields_no_rows() {
    let buffer = [100u32, 0, 0, 0];
    // SAFETY: a `u32` is valid for any bytes.
    assert!(unsafe { rows::<u32>(&buffer, 4) }.is_none());
}

#[test]
fn one_failed_table_is_marked_and_four_are_an_error() {
    let one = udp_endpoint("127.0.0.1:1".parse().expect("address"), 1);
    let some = combine([Some(vec![one]), None, Some(Vec::new()), Some(vec![one])]);
    assert!(some.is_ok_and(|c| c.incomplete && c.endpoints.len() == 2));
    assert_eq!(combine([None, None, None, None]), Err(Unavailable::Failed));
}
