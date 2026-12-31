//! The few functions of NVIDIA's management library that are needed, loaded from System32.

use std::ffi::c_void;

use tt_core::perf::{Reading, Unavailable};
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{PCSTR, w};

use super::policy::Values;

/// NVIDIA driver versions, as Windows writes them, with which `nvml.dll` is not loaded.
const BAD_DRIVERS: [&str; 1] = [
    // 566.24: NVML is reported to crash after the PC wakes from sleep
    "32.0.15.6624",
];

/// Whether NVML must stay unloaded with this driver. An unreadable version counts: the
/// kernel's values are still there.
pub(super) fn blocked(driver: Option<&str>) -> bool {
    driver.is_none_or(|version| BAD_DRIVERS.contains(&version))
}

type Device = *mut c_void;
type Call = unsafe extern "C" fn() -> i32;
type Count = unsafe extern "C" fn(*mut u32) -> i32;
type ByIndex = unsafe extern "C" fn(u32, *mut Device) -> i32;
type Pci = unsafe extern "C" fn(Device, *mut PciInfo) -> i32;
type Read = unsafe extern "C" fn(Device, *mut u32) -> i32;
type ReadKind = unsafe extern "C" fn(Device, u32, *mut u32) -> i32;

/// `nvmlPciInfo_t` of version 3.
#[repr(C)]
#[derive(Default)]
struct PciInfo {
    bus_id_legacy: [u8; 16],
    domain: u32,
    bus: u32,
    device: u32,
    pci_device_id: u32,
    pci_sub_system_id: u32,
    bus_id: [u8; 32],
}

struct Module(HMODULE);

impl Drop for Module {
    fn drop(&mut self) {
        // SAFETY: loaded by this value. Nothing to do on failure.
        let _ = unsafe { FreeLibrary(self.0) };
    }
}

/// Initialised; dropping it shuts the library down and unloads it.
pub(super) struct Nvml {
    shutdown: Call,
    count: Count,
    by_index: ByIndex,
    pci: Pci,
    temperature: ReadKind,
    clock: ReadKind,
    power: Read,
    fan: Read,
    /// Declared last: unloaded after `shutdown` ran.
    _module: Module,
}

/// An exported function before it is given its real signature.
type Export = unsafe extern "system" fn() -> isize;

/// `$name` must be exported with the signature `$signature`.
macro_rules! symbol {
    ($module:expr, $name:literal, $signature:ty) => {{
        let name = PCSTR(concat!($name, "\0").as_ptr());
        // SAFETY: a loaded module and a NUL-terminated name.
        let address = unsafe { GetProcAddress($module, name) }.ok_or(0u32)?;
        // SAFETY: the NVML headers declare `$name` with this signature.
        unsafe { std::mem::transmute::<Export, $signature>(address) }
    }};
}

impl Nvml {
    /// The error is the Windows or NVML code.
    pub(super) fn open() -> Result<Self, u32> {
        // SAFETY: a constant name, searched in System32 only.
        let handle = unsafe { LoadLibraryExW(w!("nvml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
            .map_err(|e| e.code().0 as u32)?;
        let module = Module(handle);
        let init = symbol!(handle, "nvmlInit_v2", Call);
        let shutdown = symbol!(handle, "nvmlShutdown", Call);
        let count = symbol!(handle, "nvmlDeviceGetCount_v2", Count);
        let by_index = symbol!(handle, "nvmlDeviceGetHandleByIndex_v2", ByIndex);
        let pci = symbol!(handle, "nvmlDeviceGetPciInfo_v3", Pci);
        let temperature = symbol!(handle, "nvmlDeviceGetTemperature", ReadKind);
        let clock = symbol!(handle, "nvmlDeviceGetClockInfo", ReadKind);
        let power = symbol!(handle, "nvmlDeviceGetPowerUsage", Read);
        let fan = symbol!(handle, "nvmlDeviceGetFanSpeed", Read);
        // SAFETY: no arguments.
        let status = unsafe { init() };
        if status != 0 {
            return Err(status as u32);
        }
        // Built only now: dropping it calls `nvmlShutdown`, which must match an init.
        Ok(Self {
            shutdown,
            count,
            by_index,
            pci,
            temperature,
            clock,
            power,
            fan,
            _module: module,
        })
    }

    /// The device at a PCI bus (segment in the upper bits) and device number.
    fn device(&self, (bus, device): (u32, u32)) -> Option<Device> {
        let mut count = 0u32;
        // SAFETY: initialised; a valid out pointer.
        if unsafe { (self.count)(&mut count) } != 0 {
            return None;
        }
        (0..count).find_map(|index| {
            let mut handle: Device = std::ptr::null_mut();
            let mut info = PciInfo::default();
            // SAFETY: initialised; valid out pointers, `info` has the version 3 layout.
            let found = unsafe {
                (self.by_index)(index, &mut handle) == 0 && (self.pci)(handle, &mut info) == 0
            };
            let same = info.bus == bus & 0xFF && info.domain == bus >> 8 && info.device == device;
            (found && same).then_some(handle)
        })
    }

    /// `None` if NVML does not know the device.
    pub(super) fn values(&self, pci: (u32, u32)) -> Option<Values> {
        let device = self.device(pci)?;
        let read = |call: Read| {
            let mut value = 0u32;
            // SAFETY: a device handle of this session and a valid out pointer.
            (unsafe { call(device, &mut value) } == 0).then_some(value)
        };
        let read_kind = |call: ReadKind| {
            let mut value = 0u32;
            // SAFETY: as above; 0 is the GPU sensor and the graphics clock.
            (unsafe { call(device, 0, &mut value) } == 0).then_some(value)
        };
        Some(Values {
            temperature: positive(read_kind(self.temperature), Unavailable::NoGpuTemperature)
                .map(|c| c as f32),
            power_watts: positive(read(self.power), Unavailable::NotReported)
                .map(|milliwatts| milliwatts as f32 / 1000.0),
            clock_mhz: positive(read_kind(self.clock), Unavailable::NotReported),
            // A fan at rest is a real 0; a GPU without one answers with an error.
            fan_percent: read(self.fan)
                .map(|p| p as f32)
                .ok_or(Unavailable::NotReported),
        })
    }
}

/// For values where 0 means that the driver has none.
fn positive(value: Option<u32>, reason: Unavailable) -> Reading<u32> {
    value.filter(|&v| v > 0).ok_or(reason)
}

impl Drop for Nvml {
    fn drop(&mut self) {
        // SAFETY: balances the successful init; the library is still loaded.
        let _ = unsafe { (self.shutdown)() };
    }
}

#[cfg(test)]
mod tests;
