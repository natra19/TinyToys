//! The battery class driver. Several batteries are added up.

use tt_core::perf::{Reading, Unavailable};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, GUID_DEVCLASS_BATTERY, HDEVINFO,
    SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList,
    SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::System::Power::{
    IOCTL_BATTERY_QUERY_INFORMATION, IOCTL_BATTERY_QUERY_STATUS, IOCTL_BATTERY_QUERY_TAG,
};
use windows::core::PCWSTR;

use crate::handle::OwnedHandle;
use crate::perf::BatteryFacts;
use crate::perf::ioctl::{self, u32_at};

/// Capacities are then in an unnamed unit, not mWh.
const RELATIVE: u32 = 0x4000_0000;
const UNKNOWN_RATE: u32 = 0x8000_0000;
const UNKNOWN: u32 = u32::MAX;

pub(super) struct Devices(Vec<OwnedHandle>);

pub(super) struct Readout {
    pub(super) flags: u32,
    pub(super) rate_mw: Reading<i64>,
    pub(super) design_mwh: Reading<u64>,
    pub(super) full_mwh: Reading<u64>,
    pub(super) cycles: Reading<u32>,
    pub(super) chemistry: Reading<String>,
}

struct InfoList(HDEVINFO);

impl Drop for InfoList {
    fn drop(&mut self) {
        // SAFETY: the list is owned by this value.
        let _ = unsafe { SetupDiDestroyDeviceInfoList(self.0) };
    }
}

/// The NUL-terminated path of the interface at `index`.
fn path(list: &InfoList, index: u32) -> Option<Vec<u16>> {
    let class = GUID_DEVCLASS_BATTERY;
    let mut interface = SP_DEVICE_INTERFACE_DATA {
        cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
        ..Default::default()
    };
    // SAFETY: a live list; the struct carries its size.
    unsafe { SetupDiEnumDeviceInterfaces(list.0, None, &class, index, &mut interface) }.ok()?;
    let mut size = 0u32;
    // SAFETY: a size query, which fails by design.
    let _ = unsafe {
        SetupDiGetDeviceInterfaceDetailW(list.0, &interface, None, 0, Some(&mut size), None)
    };
    // `u32` elements give the detail struct its alignment.
    let mut buffer = vec![0u32; (size as usize).div_ceil(4).max(2)];
    let detail = buffer
        .as_mut_ptr()
        .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
    // SAFETY: the buffer holds `size` bytes and starts with the fixed struct size.
    unsafe {
        (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        SetupDiGetDeviceInterfaceDetailW(list.0, &interface, Some(detail), size, None, None)
            .ok()?;
    }
    // The path follows the 4-byte `cbSize`.
    let units = buffer[1..]
        .iter()
        .flat_map(|w| [*w as u16, (*w >> 16) as u16]);
    Some(units.take_while(|&u| u != 0).chain([0]).collect())
}

impl Devices {
    pub(super) fn open() -> Self {
        let class = GUID_DEVCLASS_BATTERY;
        // SAFETY: a class GUID and the flags for present interfaces.
        let list = unsafe {
            SetupDiGetClassDevsW(
                Some(&class),
                PCWSTR::null(),
                None,
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            )
        };
        let Ok(list) = list.map(InfoList) else {
            return Self(Vec::new());
        };
        let devices = (0..8)
            .map_while(|index| path(&list, index))
            .filter_map(|path| ioctl::open(&path, GENERIC_READ.0).ok());
        Self(devices.collect())
    }

    pub(super) fn facts(&self) -> Vec<BatteryFacts> {
        let readouts = self.0.iter().filter_map(one);
        let facts = readouts.map(|r| BatteryFacts {
            design_mwh: r.design_mwh,
            full_mwh: r.full_mwh,
            cycles: r.cycles,
            chemistry: r.chemistry,
        });
        facts.collect()
    }

    /// `None` if no battery answers.
    pub(super) fn read(&self) -> Option<Readout> {
        self.0.iter().filter_map(one).reduce(add)
    }
}

fn add(a: Readout, b: Readout) -> Readout {
    Readout {
        flags: a.flags | b.flags,
        rate_mw: a.rate_mw.and_then(|x| b.rate_mw.map(|y| x + y)),
        design_mwh: a.design_mwh.and_then(|x| b.design_mwh.map(|y| x + y)),
        full_mwh: a.full_mwh.and_then(|x| b.full_mwh.map(|y| x + y)),
        cycles: a.cycles,
        chemistry: a.chemistry,
    }
}

fn one(device: &OwnedHandle) -> Option<Readout> {
    let mut tag = [0u8; 4];
    ioctl::control(
        device,
        IOCTL_BATTERY_QUERY_TAG,
        &0u32.to_le_bytes(),
        &mut tag,
    )
    .ok()?;
    // BATTERY_WAIT_STATUS: the tag and no waiting.
    let mut wait = [0u8; 20];
    wait[..4].copy_from_slice(&tag);
    let mut status = [0u8; 16];
    ioctl::control(device, IOCTL_BATTERY_QUERY_STATUS, &wait, &mut status).ok()?;
    // BATTERY_QUERY_INFORMATION: the tag and level 0, BatteryInformation.
    let mut query = [0u8; 12];
    query[..4].copy_from_slice(&tag);
    let mut info = [0u8; 36];
    ioctl::control(device, IOCTL_BATTERY_QUERY_INFORMATION, &query, &mut info).ok()?;
    Some(parse(&status, &info))
}

/// From BATTERY_STATUS and BATTERY_INFORMATION.
fn parse(status: &[u8; 16], info: &[u8; 36]) -> Readout {
    let word = |buffer: &[u8], offset| u32_at(buffer, offset).unwrap_or(UNKNOWN);
    let relative = word(info, 0) & RELATIVE != 0;
    let known = |value: u32| {
        (!relative && value != 0 && value != UNKNOWN)
            .then_some(u64::from(value))
            .ok_or(Unavailable::NotReported)
    };
    let rate = word(status, 12);
    let cycles = word(info, 32);
    Readout {
        flags: word(status, 0),
        rate_mw: (!relative && rate != UNKNOWN_RATE)
            .then_some(i64::from(rate as i32))
            .ok_or(Unavailable::NotReported),
        design_mwh: known(word(info, 12)),
        full_mwh: known(word(info, 16)),
        cycles: (cycles != 0 && cycles != UNKNOWN)
            .then_some(cycles)
            .ok_or(Unavailable::NotReported),
        chemistry: chemistry(&info[8..12]),
    }
}

/// The four letters of `BATTERY_INFORMATION.Chemistry`.
fn chemistry(code: &[u8]) -> Reading<String> {
    let code: String = code
        .iter()
        .take_while(|&&b| b != 0)
        .map(|&b| char::from(b).to_ascii_uppercase())
        .collect();
    let name = match code.trim() {
        "LION" | "LI-I" => "Lithium-ion",
        "LIP" | "LIPO" => "Lithium polymer",
        "NIMH" => "Nickel-metal hydride",
        "NICD" => "Nickel-cadmium",
        "PBAC" => "Lead acid",
        _ => return Err(Unavailable::NotReported),
    };
    Ok(name.to_owned())
}
