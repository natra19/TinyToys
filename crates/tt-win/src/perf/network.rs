//! Connected physical network adapters. Addresses, aliases and network names are not read.

use std::time::{Duration, Instant};

use tt_core::perf::{
    Demand, DeviceData, DeviceId, DeviceSample, NetworkSample, Reading, Unavailable,
};
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetIfEntry2, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2,
};
use windows::Win32::NetworkManagement::Ndis::{
    IfOperStatusUp, MediaConnectStateConnected, NET_LUID_LH,
};

use super::wanted;

/// How often the adapter list is read again; counters are read every sample.
const REFRESH: Duration = Duration::from_secs(5);
const HARDWARE: u8 = 1;
const FILTER: u8 = 2;
const CONNECTOR: u8 = 4;
const ETHERNET: u32 = 6;
const WIFI: u32 = 71;

#[derive(Default)]
pub(super) struct Network {
    luids: Vec<u64>,
    listed_at: Option<Instant>,
    previous: Vec<(u64, Counters)>,
}

#[derive(Clone, Copy)]
struct Counters {
    at: Instant,
    received: u64,
    sent: u64,
}

/// A physical adapter that is up and connected.
fn listed(flags: u8, up: bool, connected: bool) -> bool {
    flags & (HARDWARE | CONNECTOR) == HARDWARE | CONNECTOR && flags & FILTER == 0 && up && connected
}

fn is_listed(row: &MIB_IF_ROW2) -> bool {
    listed(
        row.InterfaceAndOperStatusFlags._bitfield,
        row.OperStatus == IfOperStatusUp,
        row.MediaConnectState == MediaConnectStateConnected,
    )
}

/// The LUIDs of the listed adapters, or the error code.
fn adapters() -> Result<Vec<u64>, u32> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: a valid out pointer; the table is freed below.
    let status = unsafe { GetIfTable2(&mut table) };
    if status.0 != 0 {
        return Err(status.0);
    }
    // SAFETY: on success the table holds `NumEntries` rows after its header.
    let rows = unsafe {
        std::slice::from_raw_parts(
            (&raw const (*table).Table).cast::<MIB_IF_ROW2>(),
            (*table).NumEntries as usize,
        )
    };
    // SAFETY: every member of the union is the same 64 bits.
    let mut luids: Vec<u64> = rows
        .iter()
        .filter(|row| is_listed(row))
        .map(|row| unsafe { row.InterfaceLuid.Value })
        .collect();
    // SAFETY: allocated by GetIfTable2 and not used afterwards.
    unsafe { FreeMibTable(table.cast()) };
    luids.sort_unstable();
    Ok(luids)
}

fn row(luid: u64) -> Option<MIB_IF_ROW2> {
    let mut row = MIB_IF_ROW2 {
        InterfaceLuid: NET_LUID_LH { Value: luid },
        ..Default::default()
    };
    // SAFETY: the row names the interface by its LUID.
    let status = unsafe { GetIfEntry2(&mut row) };
    (status.0 == 0).then_some(row)
}

/// Bits per second between two readings of a byte counter.
fn rate(before: u64, now: u64, elapsed: Duration) -> Reading<f64> {
    // A counter that went back was reset.
    let bytes = now.checked_sub(before).ok_or(Unavailable::NotMeasuredYet)?;
    if elapsed.is_zero() {
        return Err(Unavailable::NotMeasuredYet);
    }
    Ok(bytes as f64 * 8.0 / elapsed.as_secs_f64())
}

impl Network {
    pub(super) fn sample(&mut self, demand: &Demand, out: &mut Vec<DeviceSample>) {
        if self.listed_at.is_none_or(|at| at.elapsed() >= REFRESH) {
            self.listed_at = Some(Instant::now());
            match adapters() {
                Ok(luids) => self.luids = luids,
                Err(code) => tracing::warn!(source = "network list", code, "not read"),
            }
        }
        self.previous.retain(|(luid, _)| self.luids.contains(luid));
        for index in 0..self.luids.len() {
            let luid = self.luids[index];
            if wanted(demand, DeviceId::Network(luid)).is_none() {
                continue;
            }
            let Some(row) = row(luid).filter(is_listed) else {
                // Gone or disconnected: read the list again next time.
                self.listed_at = None;
                continue;
            };
            out.push(self.device(luid, &row));
        }
    }

    fn device(&mut self, luid: u64, row: &MIB_IF_ROW2) -> DeviceSample {
        let now = Counters {
            at: Instant::now(),
            received: row.InOctets,
            sent: row.OutOctets,
        };
        let before = match self.previous.iter_mut().find(|(l, _)| *l == luid) {
            Some((_, counters)) => Some(std::mem::replace(counters, now)),
            None => {
                self.previous.push((luid, now));
                None
            }
        };
        let speed = |pick: fn(&Counters) -> u64| match &before {
            Some(before) => rate(pick(before), pick(&now), now.at - before.at),
            None => Err(Unavailable::NotMeasuredYet),
        };
        let link = row.ReceiveLinkSpeed;
        let end = row
            .Description
            .iter()
            .position(|&u| u == 0)
            .unwrap_or(row.Description.len());
        DeviceSample {
            id: DeviceId::Network(luid),
            name: match row.Type {
                WIFI => "Wi-Fi",
                ETHERNET => "Ethernet",
                _ => "Network",
            }
            .to_owned(),
            data: DeviceData::Network(NetworkSample {
                adapter: String::from_utf16_lossy(&row.Description[..end]),
                link_bits_per_s: (link != 0 && link != u64::MAX)
                    .then_some(link)
                    .ok_or(Unavailable::NotReported),
                receive_bits_per_s: speed(|c| c.received),
                send_bits_per_s: speed(|c| c.sent),
            }),
        }
    }
}

#[cfg(test)]
mod tests;
