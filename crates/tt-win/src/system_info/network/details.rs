//! The addresses of the connected adapters (`GetAdaptersAddresses`) and the driver of each
//! adapter, found through `NetCfgInstanceId` in the driver's key.

use std::net::{Ipv4Addr, Ipv6Addr};

use tt_core::perf::system::NetworkAdapter;
use tt_core::perf::{Reading, Unavailable};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_Driver, DEVPKEY_Device_DriverDate, DEVPKEY_Device_DriverVersion,
};
use windows::Win32::Foundation::ERROR_BUFFER_OVERFLOW;
use windows::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_FRIENDLY_NAME,
    GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6, SOCKET_ADDRESS,
};
use windows::core::{GUID, PCWSTR, w};

use super::super::{graphics, hklm};
use crate::perf::devnode::{self, property, text};
use crate::wipe::wipe;

/// GUID_DEVCLASS_NET in the string form the list filter takes.
const NET_CLASS: PCWSTR = w!("{4d36e972-e325-11ce-bfc1-08002be10318}");
/// Most adapters have a few addresses of a kind; a longer list is not read by anyone.
const MOST: usize = 4;

/// The adapters as Windows lists them, in a buffer that is zeroed when dropped.
pub(super) struct Addresses(Vec<u64>);

impl Drop for Addresses {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

impl Addresses {
    /// Empty if Windows does not answer.
    pub(super) fn read() -> Self {
        let flags = GAA_FLAG_INCLUDE_GATEWAYS
            | GAA_FLAG_SKIP_ANYCAST
            | GAA_FLAG_SKIP_MULTICAST
            | GAA_FLAG_SKIP_FRIENDLY_NAME;
        let mut size = 16 * 1024u32;
        // The list can grow between two calls.
        for _ in 0..3 {
            // `u64` elements give the structs their alignment.
            let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
            // SAFETY: the buffer holds `size` bytes.
            let status = unsafe {
                GetAdaptersAddresses(
                    u32::from(AF_UNSPEC.0),
                    flags,
                    None,
                    Some(buffer.as_mut_ptr().cast()),
                    &mut size,
                )
            };
            if status == 0 {
                return Self(buffer);
            }
            wipe(&mut buffer);
            if status != ERROR_BUFFER_OVERFLOW.0 {
                break;
            }
        }
        Self(Vec::new())
    }

    fn adapters(&self) -> impl Iterator<Item = &IP_ADAPTER_ADDRESSES_LH> {
        let head = (!self.0.is_empty()).then(|| self.0.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>());
        // SAFETY: a filled buffer is a list of structs whose pointers stay inside it, and it
        // lives as long as `self`.
        std::iter::successors(head.map(|p| unsafe { &*p }), |a| unsafe { a.Next.as_ref() })
    }

    pub(super) fn fill(&self, index: u32, found: &mut NetworkAdapter) {
        // SAFETY: the union holds the length and index pair.
        let ours =
            |a: &&IP_ADAPTER_ADDRESSES_LH| unsafe { a.Anonymous1.Anonymous.IfIndex } == index;
        let Some(adapter) = self.adapters().find(ours) else {
            return;
        };
        let mut next = adapter.FirstUnicastAddress;
        // SAFETY: each pointer of the lists below is null or points into the buffer.
        while let Some(entry) = unsafe { next.as_ref() } {
            match ip(&entry.Address) {
                Some(Ip::V4(address)) => add(&mut found.ipv4, address.to_string()),
                Some(Ip::V6(address)) if !address.is_unicast_link_local() => {
                    add(&mut found.ipv6, address.to_string());
                }
                _ => {}
            }
            next = entry.Next;
        }
        let mut next = adapter.FirstGatewayAddress;
        // SAFETY: as above.
        while let Some(entry) = unsafe { next.as_ref() } {
            if let Some(address) = ip(&entry.Address) {
                add(&mut found.gateways, address.to_string());
            }
            next = entry.Next;
        }
        let mut next = adapter.FirstDnsServerAddress;
        // SAFETY: as above.
        while let Some(entry) = unsafe { next.as_ref() } {
            if let Some(address) = ip(&entry.Address).filter(|a| !placeholder(a)) {
                add(&mut found.dns, address.to_string());
            }
            next = entry.Next;
        }
    }
}

fn add(list: &mut Vec<String>, text: String) {
    if list.len() < MOST && !list.contains(&text) {
        list.push(text);
    }
}

#[derive(Clone, Copy)]
enum Ip {
    V4(Ipv4Addr),
    V6(Ipv6Addr),
}

impl std::fmt::Display for Ip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::V4(address) => address.fmt(f),
            Self::V6(address) => address.fmt(f),
        }
    }
}

/// The site-local addresses Windows lists as DNS servers when none is set.
fn placeholder(address: &Ip) -> bool {
    matches!(address, Ip::V6(a) if a.segments()[0] == 0xfec0)
}

fn ip(address: &SOCKET_ADDRESS) -> Option<Ip> {
    let length = usize::try_from(address.iSockaddrLength).ok()?;
    // SAFETY: null or a socket address of `iSockaddrLength` bytes.
    let family = unsafe { address.lpSockaddr.as_ref() }?.sa_family;
    if family == AF_INET && length >= size_of::<SOCKADDR_IN>() {
        // SAFETY: the family and the length say what it is.
        let v4 = unsafe { address.lpSockaddr.cast::<SOCKADDR_IN>().read_unaligned() };
        // SAFETY: every view of the union is the same four bytes.
        let raw = unsafe { v4.sin_addr.S_un.S_addr };
        Some(Ip::V4(Ipv4Addr::from(raw.to_ne_bytes())))
    } else if family == AF_INET6 && length >= size_of::<SOCKADDR_IN6>() {
        // SAFETY: as above.
        let v6 = unsafe { address.lpSockaddr.cast::<SOCKADDR_IN6>().read_unaligned() };
        // SAFETY: as above, sixteen bytes.
        Some(Ip::V6(Ipv6Addr::from(unsafe { v6.sin6_addr.u.Byte })))
    } else {
        None
    }
}

/// The interface id each present network device carries, and the device's node.
pub(super) fn drivers() -> Vec<(String, u32)> {
    let Ok(ids) = devnode::present(Some(NET_CLASS)) else {
        return Vec::new();
    };
    ids.iter()
        .filter_map(|id| {
            let node = devnode::locate(id)?;
            let key = text(&property(node, &DEVPKEY_Device_Driver)?);
            let key = format!(r"SYSTEM\CurrentControlSet\Control\Class\{key}");
            let interface = hklm::string(&key, "NetCfgInstanceId").ok()?;
            Some((interface.to_ascii_uppercase(), node))
        })
        .collect()
}

fn braced(id: &GUID) -> String {
    format!("{{{id:?}}}").to_ascii_uppercase()
}

/// The version and date of the driver of the interface `id`.
pub(super) fn driver(id: &GUID, drivers: &[(String, u32)]) -> (Reading<String>, Reading<String>) {
    let wanted = braced(id);
    let Some(&(_, node)) = drivers.iter().find(|(interface, _)| *interface == wanted) else {
        return (Err(Unavailable::NotReported), Err(Unavailable::NotReported));
    };
    let version = devnode::string(node, &DEVPKEY_Device_DriverVersion);
    (
        version.ok_or(Unavailable::NotReported),
        graphics::date(property(node, &DEVPKEY_Device_DriverDate)),
    )
}
