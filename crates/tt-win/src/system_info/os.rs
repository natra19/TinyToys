//! Edition, version, activation, TPM, Secure Boot and the facts of this installation.

use tt_core::perf::system::{Activation, Tpm, WindowsInfo};
use tt_core::perf::{Reading, Unavailable};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME, TBS_E_TPM_NOT_FOUND};
use windows::Win32::Globalization::{
    GetLocaleInfoW, GetUserDefaultUILanguage, LOCALE_SENGLISHDISPLAYNAME,
};
use windows::Win32::Security::Authentication::Identity::{
    SL_GEN_STATE_INVALID_LICENSE, SL_GEN_STATE_IS_GENUINE, SL_GEN_STATE_TAMPERED, SL_GENUINE_STATE,
    SLIsGenuineLocal,
};
use windows::Win32::System::SystemInformation::{
    ComputerNamePhysicalDnsHostname, GetComputerNameExW, GetTickCount64,
};
use windows::Win32::System::Time::FileTimeToSystemTime;
use windows::Win32::System::TpmBaseServices::{TPM_DEVICE_INFO, Tbsi_GetDeviceInfo};
use windows::core::{GUID, PWSTR};

use super::{hklm, processor};

const VERSION_KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
const SECURE_BOOT_KEY: &str = r"SYSTEM\CurrentControlSet\Control\SecureBoot\State";
/// The first Windows 11 build; `ProductName` still says Windows 10 there.
const WINDOWS_11_BUILD: u32 = 22000;

/// The application id of Windows itself in the licensing service.
const WINDOWS_APPLICATION: GUID = GUID::from_u128(0x55c92734_d682_4d71_983e_d6ec3f16059f);

pub(super) fn read() -> WindowsInfo {
    let build = hklm::string(VERSION_KEY, "CurrentBuildNumber");
    let number = build.as_ref().ok().and_then(|b| b.parse().ok());
    let revision = hklm::dword(VERSION_KEY, "UBR");
    WindowsInfo {
        edition: hklm::string(VERSION_KEY, "ProductName").map(|name| edition(name, number)),
        version: hklm::string(VERSION_KEY, "DisplayVersion")
            .or_else(|_| hklm::string(VERSION_KEY, "ReleaseId")),
        build: build.map(|build| full_build(build, revision.ok())),
        activation: activation(),
        tpm: tpm(),
        secure_boot: hklm::dword(SECURE_BOOT_KEY, "UEFISecureBootEnabled").map(|v| v != 0),
        installed: hklm::dword(VERSION_KEY, "InstallDate").and_then(day),
        uptime_seconds: Ok(uptime_seconds()),
        device_name: device_name(),
        architecture: processor::architecture(),
        language: language(),
    }
}

/// Seconds since 1970 as `YYYY-MM-DD`, in UTC.
fn day(seconds: u32) -> Reading<String> {
    /// Seconds from 1601, where `FILETIME` starts, to 1970.
    const EPOCH: u64 = 11_644_473_600;
    if seconds == 0 {
        return Err(Unavailable::NotReported);
    }
    let ticks = (u64::from(seconds) + EPOCH) * 10_000_000;
    let file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut time = SYSTEMTIME::default();
    // SAFETY: valid in and out pointers.
    unsafe { FileTimeToSystemTime(&file, &mut time) }.map_err(|_| Unavailable::NotReported)?;
    Ok(format!(
        "{:04}-{:02}-{:02}",
        time.wYear, time.wMonth, time.wDay
    ))
}

/// Since the last start; a start with fast start-up does not count.
fn uptime_seconds() -> u64 {
    // SAFETY: no arguments.
    unsafe { GetTickCount64() / 1_000 }
}

fn device_name() -> Reading<String> {
    let mut buffer = [0u16; 256];
    let mut length = buffer.len() as u32;
    // SAFETY: the buffer is passed with its length in characters.
    unsafe {
        GetComputerNameExW(
            ComputerNamePhysicalDnsHostname,
            Some(PWSTR(buffer.as_mut_ptr())),
            &mut length,
        )
    }
    .map_err(|_| Unavailable::Failed)?;
    let name = buffer
        .get(..length as usize)
        .filter(|name| !name.is_empty())
        .ok_or(Unavailable::NotReported)?;
    Ok(String::from_utf16_lossy(name))
}

fn language() -> Reading<String> {
    // SAFETY: no arguments.
    let id = u32::from(unsafe { GetUserDefaultUILanguage() });
    let mut buffer = [0u16; 128];
    // SAFETY: the buffer is passed as a slice with its length.
    let length = unsafe { GetLocaleInfoW(id, LOCALE_SENGLISHDISPLAYNAME, Some(&mut buffer)) };
    // The length counts the NUL.
    let name = usize::try_from(length)
        .ok()
        .and_then(|n| buffer.get(..n.checked_sub(1)?))
        .filter(|name| !name.is_empty())
        .ok_or(Unavailable::NotReported)?;
    Ok(String::from_utf16_lossy(name))
}

fn edition(product: String, build: Option<u32>) -> String {
    match build {
        Some(build) if build >= WINDOWS_11_BUILD => product.replace("Windows 10", "Windows 11"),
        _ => product,
    }
}

fn full_build(build: String, revision: Option<u32>) -> String {
    match revision {
        Some(revision) => format!("{build}.{revision}"),
        None => build,
    }
}

fn activation() -> Reading<Activation> {
    let mut state = SL_GENUINE_STATE::default();
    // SAFETY: a valid id and out pointer; without options no window is shown.
    unsafe { SLIsGenuineLocal(&WINDOWS_APPLICATION, &mut state, None) }
        .map_err(|_| Unavailable::Failed)?;
    match state {
        SL_GEN_STATE_IS_GENUINE => Ok(Activation::Genuine),
        SL_GEN_STATE_INVALID_LICENSE | SL_GEN_STATE_TAMPERED => Ok(Activation::NotGenuine),
        _ => Err(Unavailable::NotReported),
    }
}

fn tpm() -> Reading<Tpm> {
    let mut info = TPM_DEVICE_INFO::default();
    // SAFETY: the struct is passed with its size.
    let status =
        unsafe { Tbsi_GetDeviceInfo(size_of::<TPM_DEVICE_INFO>() as u32, (&raw mut info).cast()) };
    tpm_from(status, info.tpmVersion)
}

fn tpm_from(status: u32, version: u32) -> Reading<Tpm> {
    if status == TBS_E_TPM_NOT_FOUND.0 as u32 {
        return Ok(Tpm::NotPresent);
    }
    if status != 0 {
        return Err(Unavailable::Failed);
    }
    match version {
        1 => Ok(Tpm::Version("1.2".to_owned())),
        2 => Ok(Tpm::Version("2.0".to_owned())),
        _ => Err(Unavailable::NotReported),
    }
}

#[cfg(test)]
mod tests;
