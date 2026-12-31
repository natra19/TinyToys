//! The TCP and UDP endpoints of this PC with their owning process, over IPv4 and IPv6.
//!
//! What is returned holds addresses: never log it.

use std::ffi::c_void;
use std::mem::{offset_of, size_of};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6};

use tt_core::perf::{Connections, Endpoint, Protocol, Reading, TcpState, Unavailable};
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID,
    MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID, MIB_UDP6ROW_OWNER_PID, MIB_UDP6TABLE_OWNER_PID,
    MIB_UDPROW_OWNER_PID, MIB_UDPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
};

const AF_INET: u32 = 2;
const AF_INET6: u32 = 23;
const TRIES: u32 = 8;
/// Room for endpoints that appear between the size answer and the next try.
const HEADROOM: usize = 4096;
const MAX_BYTES: usize = 32 << 20;

/// `Err` when none of the four tables can be read.
pub fn endpoints() -> Reading<Connections> {
    combine([tcp4(), tcp6(), udp4(), udp6()])
}

fn combine(tables: [Option<Vec<Endpoint>>; 4]) -> Reading<Connections> {
    if tables.iter().all(Option::is_none) {
        return Err(Unavailable::Failed);
    }
    let incomplete = tables.iter().any(Option::is_none);
    Ok(Connections {
        endpoints: tables.into_iter().flatten().flatten().collect(),
        incomplete,
    })
}

/// A table read into a buffer of the size Windows asks for, a bounded number of times.
/// `call` gets the buffer and its size in bytes and returns the Windows error.
fn read_table(mut call: impl FnMut(*mut c_void, &mut u32) -> u32) -> Option<Vec<u32>> {
    let mut buffer = vec![0u32; HEADROOM / 4];
    for _ in 0..TRIES {
        let mut size = size_of_val(buffer.as_slice()) as u32;
        let code = call(buffer.as_mut_ptr().cast(), &mut size);
        if code == NO_ERROR.0 {
            return Some(buffer);
        }
        let wanted = size as usize + HEADROOM;
        if code != ERROR_INSUFFICIENT_BUFFER.0 || wanted > MAX_BYTES {
            tracing::warn!(code, "could not read an endpoint table");
            return None;
        }
        buffer.resize(wanted.div_ceil(4), 0);
    }
    tracing::warn!("an endpoint table kept growing");
    None
}

/// The rows of a table: a count, then `count` rows from byte `offset` on. `None` if they do
/// not fit in the buffer. `Row` must be valid for any bytes.
///
/// # Safety
/// `Row` is a plain C struct of integers and byte arrays.
unsafe fn rows<Row: Copy>(buffer: &[u32], offset: usize) -> Option<impl Iterator<Item = Row>> {
    let count = *buffer.first()? as usize;
    let end = count.checked_mul(size_of::<Row>())?.checked_add(offset)?;
    if end > size_of_val(buffer) {
        tracing::warn!("an endpoint table is shorter than its count");
        return None;
    }
    let base = buffer.as_ptr().cast::<u8>();
    Some((0..count).map(move |index| {
        // SAFETY: the row lies inside the buffer (checked above), and the caller vouches that
        // any bytes are a valid `Row`.
        unsafe {
            base.add(offset + index * size_of::<Row>())
                .cast::<Row>()
                .read_unaligned()
        }
    }))
}

fn tcp(family: u32) -> Option<Vec<u32>> {
    read_table(|table, size| {
        // SAFETY: `table` is writable for `size` bytes and 4-byte aligned.
        unsafe { GetExtendedTcpTable(Some(table), size, false, family, TCP_TABLE_OWNER_PID_ALL, 0) }
    })
}

fn udp(family: u32) -> Option<Vec<u32>> {
    read_table(|table, size| {
        // SAFETY: `table` is writable for `size` bytes and 4-byte aligned.
        unsafe { GetExtendedUdpTable(Some(table), size, false, family, UDP_TABLE_OWNER_PID, 0) }
    })
}

fn tcp4() -> Option<Vec<Endpoint>> {
    let buffer = tcp(AF_INET)?;
    let offset = offset_of!(MIB_TCPTABLE_OWNER_PID, table);
    // SAFETY: the row is a struct of `u32`.
    let rows = unsafe { rows::<MIB_TCPROW_OWNER_PID>(&buffer, offset) }?;
    Some(rows.map(|row| from_tcp4(&row)).collect())
}

fn tcp6() -> Option<Vec<Endpoint>> {
    let buffer = tcp(AF_INET6)?;
    let offset = offset_of!(MIB_TCP6TABLE_OWNER_PID, table);
    // SAFETY: the row is a struct of `u32` and byte arrays.
    let rows = unsafe { rows::<MIB_TCP6ROW_OWNER_PID>(&buffer, offset) }?;
    Some(rows.map(|row| from_tcp6(&row)).collect())
}

fn udp4() -> Option<Vec<Endpoint>> {
    let buffer = udp(AF_INET)?;
    let offset = offset_of!(MIB_UDPTABLE_OWNER_PID, table);
    // SAFETY: the row is a struct of `u32`.
    let rows = unsafe { rows::<MIB_UDPROW_OWNER_PID>(&buffer, offset) }?;
    Some(rows.map(|row| from_udp4(&row)).collect())
}

fn udp6() -> Option<Vec<Endpoint>> {
    let buffer = udp(AF_INET6)?;
    let offset = offset_of!(MIB_UDP6TABLE_OWNER_PID, table);
    // SAFETY: the row is a struct of `u32` and a byte array.
    let rows = unsafe { rows::<MIB_UDP6ROW_OWNER_PID>(&buffer, offset) }?;
    Some(rows.map(|row| from_udp6(&row)).collect())
}

/// Ports are in network byte order in the low 16 bits.
fn port(field: u32) -> u16 {
    u16::from_be(field as u16)
}

/// An IPv4 field holds the four bytes of the address in order.
fn v4(address: u32, port_field: u32) -> SocketAddr {
    let address = Ipv4Addr::from(address.to_ne_bytes());
    SocketAddr::new(IpAddr::V4(address), port(port_field))
}

/// Microsoft Learn says the scope id is in network byte order; the tables hold the interface
/// index in host order (see the test that binds it again).
fn v6(address: [u8; 16], scope: u32, port_field: u32) -> SocketAddr {
    let address = Ipv6Addr::from(address);
    SocketAddr::V6(SocketAddrV6::new(address, port(port_field), 0, scope))
}

/// The `MIB_TCP_STATE` values; `DELETE_TCB` (12) is a connection that is gone.
fn state(value: u32) -> TcpState {
    match value {
        2 => TcpState::Listening,
        3 => TcpState::SynSent,
        4 => TcpState::SynReceived,
        5 => TcpState::Established,
        6 => TcpState::FinWait1,
        7 => TcpState::FinWait2,
        8 => TcpState::CloseWait,
        9 => TcpState::Closing,
        10 => TcpState::LastAck,
        11 => TcpState::TimeWait,
        _ => TcpState::Closed,
    }
}

/// The remote end of a listener means nothing.
fn tcp_endpoint(state: TcpState, local: SocketAddr, remote: SocketAddr, pid: u32) -> Endpoint {
    Endpoint {
        protocol: Protocol::Tcp,
        local,
        remote: (state != TcpState::Listening).then_some(remote),
        state: Some(state),
        pid,
    }
}

fn udp_endpoint(local: SocketAddr, pid: u32) -> Endpoint {
    Endpoint {
        protocol: Protocol::Udp,
        local,
        remote: None,
        state: None,
        pid,
    }
}

fn from_tcp4(row: &MIB_TCPROW_OWNER_PID) -> Endpoint {
    tcp_endpoint(
        state(row.dwState),
        v4(row.dwLocalAddr, row.dwLocalPort),
        v4(row.dwRemoteAddr, row.dwRemotePort),
        row.dwOwningPid,
    )
}

fn from_tcp6(row: &MIB_TCP6ROW_OWNER_PID) -> Endpoint {
    tcp_endpoint(
        state(row.dwState),
        v6(row.ucLocalAddr, row.dwLocalScopeId, row.dwLocalPort),
        v6(row.ucRemoteAddr, row.dwRemoteScopeId, row.dwRemotePort),
        row.dwOwningPid,
    )
}

fn from_udp4(row: &MIB_UDPROW_OWNER_PID) -> Endpoint {
    udp_endpoint(v4(row.dwLocalAddr, row.dwLocalPort), row.dwOwningPid)
}

fn from_udp6(row: &MIB_UDP6ROW_OWNER_PID) -> Endpoint {
    udp_endpoint(
        v6(row.ucLocalAddr, row.dwLocalScopeId, row.dwLocalPort),
        row.dwOwningPid,
    )
}

#[cfg(test)]
mod tests;
