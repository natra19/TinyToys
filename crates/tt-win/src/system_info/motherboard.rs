//! The board, the BIOS and the PC's own maker and model, from the values Windows copies out
//! of the firmware.

use tt_core::perf::system::MotherboardInfo;
use tt_core::perf::{Reading, Unavailable};
use windows::Win32::System::SystemInformation::{
    FIRMWARE_TYPE, FirmwareTypeBios, FirmwareTypeUefi, GetFirmwareType,
};

use super::hklm;
use super::smbios::meaningful;

const KEY: &str = r"HARDWARE\DESCRIPTION\System\BIOS";

/// Only these values: none of them is a serial number or an id.
pub(super) fn read() -> MotherboardInfo {
    MotherboardInfo {
        maker: value("BaseBoardManufacturer"),
        model: value("BaseBoardProduct"),
        bios_version: value("BIOSVersion"),
        bios_date: value("BIOSReleaseDate"),
        board_version: value("BaseBoardVersion"),
        bios_maker: value("BIOSVendor"),
        bios_mode: bios_mode(),
        pc_maker: value("SystemManufacturer"),
        pc_model: value("SystemProductName"),
    }
}

/// A firmware placeholder such as `System Product Name` counts as missing.
fn value(name: &str) -> Reading<String> {
    hklm::string(KEY, name).and_then(|text| meaningful(&text))
}

fn bios_mode() -> Reading<String> {
    let mut kind = FIRMWARE_TYPE::default();
    // SAFETY: a valid out pointer.
    unsafe { GetFirmwareType(&mut kind) }.map_err(|_| Unavailable::Failed)?;
    #[allow(non_upper_case_globals)]
    let name = match kind {
        FirmwareTypeUefi => "UEFI",
        FirmwareTypeBios => "Legacy BIOS",
        _ => return Err(Unavailable::NotReported),
    };
    Ok(name.to_owned())
}
