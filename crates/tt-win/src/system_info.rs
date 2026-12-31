//! The readers behind the "System info" tab: one per section, nothing else.
//!
//! **Privacy.** No reader takes a serial number, UUID, id of the machine or of a device, address,
//! computer or user name into the model, a log or an error. Firmware blobs that hold serials
//! (SMBIOS, EDID) are parsed in place for the fields shown and then zeroed. Device paths used as
//! handles stay in local variables.

mod audio;
mod devices;
mod displays;
mod edid;
mod graphics;
mod hklm;
mod memory;
mod motherboard;
mod network;
mod os;
mod power;
mod processor;
mod smbios;
mod storage;

pub(crate) use processor::{AFFINITY, GROUP_COUNT, MASKS, core_records};

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tt_core::perf::system::{Section, SectionId, SystemError, SystemSource};

/// Reads the real PC.
#[derive(Debug, Default)]
pub struct SystemInfo {
    /// The setting `vendor_disk_queries`; its owner may change it between two reads.
    vendor_disks: Arc<AtomicBool>,
}

impl SystemInfo {
    pub fn new(vendor_disks: Arc<AtomicBool>) -> Self {
        Self { vendor_disks }
    }
}

impl SystemSource for SystemInfo {
    fn load_section(&mut self, id: SectionId) -> Result<Section, SystemError> {
        Ok(match id {
            SectionId::Windows => Section::Windows(os::read()),
            SectionId::Processor => Section::Processor(processor::read()),
            SectionId::Motherboard => Section::Motherboard(motherboard::read()),
            SectionId::Memory => Section::Memory(memory::read()?),
            SectionId::Graphics => Section::Graphics(graphics::read()?),
            SectionId::Displays => Section::Displays(displays::read()?),
            SectionId::Storage => {
                Section::Storage(storage::read(self.vendor_disks.load(Ordering::SeqCst))?)
            }
            SectionId::Network => Section::Network(network::read()?),
            SectionId::Audio => Section::Audio(audio::read()?),
            SectionId::Cameras => Section::Cameras(devices::cameras()?),
            SectionId::Bluetooth => Section::Bluetooth(devices::bluetooth()?),
            SectionId::Battery => Section::Battery(power::battery()?),
            SectionId::Cooling => Section::Cooling(power::cooling()?),
            SectionId::ProblemDevices => Section::ProblemDevices(devices::problem_devices()?),
        })
    }
}
