//! How addresses, states and a copied row are written.

use std::net::{IpAddr, SocketAddr};

use tt_core::perf::{Protocol, TcpState};

use super::Entry;
use crate::format::MISSING;

const COPY_HEADER: &str =
    "Protocol\tLocal address\tLocal port\tRemote address\tRemote port\tState\tPID\tProcess";

/// Dotted IPv4; IPv6 in its short form, with `%<scope>` when the scope id is not 0.
pub fn address(socket: SocketAddr) -> String {
    match socket {
        SocketAddr::V6(v6) if v6.scope_id() != 0 => format!("{}%{}", v6.ip(), v6.scope_id()),
        _ => socket.ip().to_string(),
    }
}

/// `address:port`, with brackets around an IPv6 address.
pub fn address_and_port(socket: SocketAddr) -> String {
    match socket.ip() {
        IpAddr::V6(_) => format!("[{}]:{}", address(socket), socket.port()),
        IpAddr::V4(_) => format!("{}:{}", address(socket), socket.port()),
    }
}

/// The tooltip of an address that stands for every interface.
pub fn address_tip(socket: SocketAddr) -> &'static str {
    match socket.ip().is_unspecified() {
        true => "All interfaces",
        false => "",
    }
}

pub fn protocol_text(protocol: Protocol) -> &'static str {
    match protocol {
        Protocol::Tcp => "TCP",
        Protocol::Udp => "UDP",
    }
}

pub fn state_text(state: TcpState) -> &'static str {
    match state {
        TcpState::Listening => "Listening",
        TcpState::Established => "Established",
        TcpState::SynSent => "SYN sent",
        TcpState::SynReceived => "SYN received",
        TcpState::FinWait1 => "FIN wait 1",
        TcpState::FinWait2 => "FIN wait 2",
        TcpState::CloseWait => "Close wait",
        TcpState::Closing => "Closing",
        TcpState::LastAck => "Last ACK",
        TcpState::TimeWait => "Time wait",
        TcpState::Closed => "Closed",
    }
}

/// The header and one row, tab separated.
pub fn copy_text(entry: &Entry) -> String {
    let e = &entry.endpoint;
    let missing = || MISSING.to_owned();
    let values = [
        protocol_text(e.protocol).to_owned(),
        address(e.local),
        e.local.port().to_string(),
        e.remote.map_or_else(missing, address),
        e.remote.map_or_else(missing, |r| r.port().to_string()),
        e.state.map_or_else(missing, |s| state_text(s).to_owned()),
        e.pid.to_string(),
        entry
            .owner
            .as_ref()
            .map_or_else(missing, |o| o.name.replace(['\t', '\r', '\n'], " ")),
    ];
    format!("{COPY_HEADER}\n{}", values.join("\t"))
}

/// `214 endpoints`.
pub fn count_word(count: usize) -> &'static str {
    match count {
        1 => "endpoint",
        _ => "endpoints",
    }
}
