//! Physical network adapters, connected or not. The name of the connection is never read. The
//! MAC and IP addresses are read to be shown; they are never logged.

mod details;

use tt_core::perf::system::{LinkState, NetworkAdapter, NetworkInfo, NetworkKind, SystemError};
use tt_core::perf::{Reading, Unavailable};
use windows::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2;
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetIfTable2Ex, MIB_IF_TABLE2, MibIfTableNormalWithoutStatistics,
};
use windows::Win32::NetworkManagement::Ndis::{IfOperStatusUp, MediaConnectStateConnected};

use crate::wipe::wipe;

const HARDWARE: u8 = 1;
const FILTER: u8 = 2;
const CONNECTOR: u8 = 4;
const ETHERNET: u32 = 6;
const WIFI: u32 = 71;

pub(super) fn read() -> Result<NetworkInfo, SystemError> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // The statistics, which nothing here shows, take seconds to collect on some adapters.
    // SAFETY: a valid out pointer; the table is freed below.
    let status = unsafe { GetIfTable2Ex(MibIfTableNormalWithoutStatistics, &mut table) };
    if status.0 != 0 {
        return Err(SystemError::Windows(status.0 as i32));
    }
    // SAFETY: on success the table holds `NumEntries` rows after its header.
    let rows = unsafe {
        std::slice::from_raw_parts(
            (&raw const (*table).Table).cast::<MIB_IF_ROW2>(),
            (*table).NumEntries as usize,
        )
    };
    let addresses = details::Addresses::read();
    let drivers = details::drivers();
    let adapters = rows
        .iter()
        .filter(|row| physical(row.InterfaceAndOperStatusFlags._bitfield))
        .map(|row| {
            let up = row.OperStatus == IfOperStatusUp
                && row.MediaConnectState == MediaConnectStateConnected;
            let mut found = adapter(&row.Description, row.Type, up, row.ReceiveLinkSpeed);
            let length = (row.PhysicalAddressLength as usize).min(row.PhysicalAddress.len());
            found.mac = mac(&row.PhysicalAddress[..length]);
            (found.driver_version, found.driver_date) =
                details::driver(&row.InterfaceGuid, &drivers);
            if up {
                addresses.fill(row.InterfaceIndex, &mut found);
            }
            found
        })
        .collect();
    let length = std::mem::offset_of!(MIB_IF_TABLE2, Table) + size_of_val(rows);
    // The table holds MAC addresses, connection names and interface ids.
    // SAFETY: the table is one allocation at least this long; `rows` is not used any more.
    wipe(unsafe { std::slice::from_raw_parts_mut(table.cast::<u8>(), length) });
    // SAFETY: allocated by GetIfTable2Ex and not used afterwards.
    unsafe { FreeMibTable(table.cast()) };
    Ok(NetworkInfo { adapters })
}

/// A real adapter with a connector, not a filter bound on top of one.
fn physical(flags: u8) -> bool {
    flags & (HARDWARE | CONNECTOR) == HARDWARE | CONNECTOR && flags & FILTER == 0
}

fn adapter(description: &[u16], kind: u32, up: bool, speed: u64) -> NetworkAdapter {
    let end = description
        .iter()
        .position(|&u| u == 0)
        .unwrap_or(description.len());
    NetworkAdapter {
        description: String::from_utf16_lossy(&description[..end]),
        kind: match kind {
            ETHERNET => NetworkKind::Ethernet,
            WIFI => NetworkKind::WiFi,
            _ => NetworkKind::Other,
        },
        state: Ok(if up {
            LinkState::Connected
        } else {
            LinkState::Disconnected
        }),
        link_speed_bps: link_speed(up, speed),
        mac: Err(Unavailable::NotReported),
        ipv4: Vec::new(),
        ipv6: Vec::new(),
        gateways: Vec::new(),
        dns: Vec::new(),
        driver_version: Err(Unavailable::NotReported),
        driver_date: Err(Unavailable::NotReported),
    }
}

fn mac(bytes: &[u8]) -> Reading<String> {
    if bytes.iter().all(|&b| b == 0) {
        return Err(Unavailable::NotReported);
    }
    let parts: Vec<String> = bytes.iter().map(|b| format!("{b:02X}")).collect();
    Ok(parts.join("-"))
}

fn link_speed(up: bool, speed: u64) -> Reading<u64> {
    (up && speed != 0 && speed != u64::MAX)
        .then_some(speed)
        .ok_or(Unavailable::NotReported)
}

#[cfg(test)]
mod tests;
