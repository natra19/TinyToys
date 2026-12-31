//! The "System info" tab: one typed struct per section, filled by a [`SystemSource`] (`tt-win`).
//!
//! **Privacy.** No type here has a field for serial numbers, UUIDs, `MachineGuid`, product keys
//! or ids, SSID, Bluetooth addresses, PnP instance ids, user name or volume labels, and none may
//! be added: they are never read into the model. The device name and the network addresses (MAC
//! and IP) are read to be shown on their own pages; they are never logged or copied. Names the
//! user can change are documented as such and are never logged or copied. Network connection
//! names are not a field at all. Wherever Windows has both a device description and a friendly
//! name that the user (or the computer name) can end up in, the source reads the description.

mod sections;

pub use sections::{
    Activation, AudioDevice, AudioDirection, AudioInfo, BatteryCapacity, BatteryInfo, BatteryPower,
    BluetoothAdapter, BluetoothInfo, Caches, Camera, CamerasInfo, CoolingInfo, DiskHealth,
    DiskKind, Display, DisplaysInfo, Fan, FanKind, FanSpeed, GraphicsAdapter, GraphicsInfo, Hdr,
    HybridCores, LinkState, MemoryInfo, MemorySlot, MotherboardInfo, NetworkAdapter, NetworkInfo,
    NetworkKind, PairedDevice, PhysicalDisk, ProblemDevice, ProblemDevicesInfo, ProcessorInfo,
    Resolution, StorageInfo, Tpm, Volume, WindowsInfo,
};

/// The sections, in the order they are shown and loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SectionId {
    Windows,
    Processor,
    Motherboard,
    Memory,
    Graphics,
    Displays,
    Storage,
    Network,
    Audio,
    Cameras,
    Bluetooth,
    Battery,
    Cooling,
    ProblemDevices,
}

impl SectionId {
    pub const ALL: [Self; 14] = [
        Self::Windows,
        Self::Processor,
        Self::Motherboard,
        Self::Memory,
        Self::Graphics,
        Self::Displays,
        Self::Storage,
        Self::Network,
        Self::Audio,
        Self::Cameras,
        Self::Bluetooth,
        Self::Battery,
        Self::Cooling,
        Self::ProblemDevices,
    ];

    /// The stable id, as in `sys-section-<id>`.
    pub fn id(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Processor => "processor",
            Self::Motherboard => "motherboard",
            Self::Memory => "memory",
            Self::Graphics => "graphics",
            Self::Displays => "displays",
            Self::Storage => "storage",
            Self::Network => "network",
            Self::Audio => "audio",
            Self::Cameras => "cameras",
            Self::Bluetooth => "bluetooth",
            Self::Battery => "battery",
            Self::Cooling => "cooling",
            Self::ProblemDevices => "problem-devices",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Windows => "Windows",
            Self::Processor => "Processor",
            Self::Motherboard => "Motherboard",
            Self::Memory => "Memory",
            Self::Graphics => "Graphics",
            Self::Displays => "Displays",
            Self::Storage => "Storage",
            Self::Network => "Network",
            Self::Audio => "Audio",
            Self::Cameras => "Cameras",
            Self::Bluetooth => "Bluetooth",
            Self::Battery => "Battery",
            Self::Cooling => "Cooling",
            Self::ProblemDevices => "Problem devices",
        }
    }
}

/// What one section holds.
#[derive(Clone, Debug, PartialEq)]
pub enum Section {
    Windows(WindowsInfo),
    Processor(ProcessorInfo),
    Motherboard(MotherboardInfo),
    Memory(MemoryInfo),
    Graphics(GraphicsInfo),
    Displays(DisplaysInfo),
    Storage(StorageInfo),
    Network(NetworkInfo),
    Audio(AudioInfo),
    Cameras(CamerasInfo),
    Bluetooth(BluetoothInfo),
    Battery(BatteryInfo),
    Cooling(CoolingInfo),
    ProblemDevices(ProblemDevicesInfo),
}

impl Section {
    pub fn id(&self) -> SectionId {
        match self {
            Self::Windows(_) => SectionId::Windows,
            Self::Processor(_) => SectionId::Processor,
            Self::Motherboard(_) => SectionId::Motherboard,
            Self::Memory(_) => SectionId::Memory,
            Self::Graphics(_) => SectionId::Graphics,
            Self::Displays(_) => SectionId::Displays,
            Self::Storage(_) => SectionId::Storage,
            Self::Network(_) => SectionId::Network,
            Self::Audio(_) => SectionId::Audio,
            Self::Cameras(_) => SectionId::Cameras,
            Self::Bluetooth(_) => SectionId::Bluetooth,
            Self::Battery(_) => SectionId::Battery,
            Self::Cooling(_) => SectionId::Cooling,
            Self::ProblemDevices(_) => SectionId::ProblemDevices,
        }
    }
}

/// Why a whole section could not be read. Holds codes only, so it is safe to log.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SystemError {
    /// A Windows call failed with this `HRESULT` or error code.
    #[error("a Windows call failed with code {0:#010x}")]
    Windows(i32),
    /// What came back could not be understood.
    #[error("Windows returned data that could not be read")]
    Malformed,
    /// Nothing reads this section.
    #[error("the section cannot be read")]
    Unsupported,
    #[error("the reading stopped unexpectedly")]
    Panicked,
    #[error("the section did not answer in time")]
    TimedOut,
}

/// Reads one section at a time. It is made and used on one worker thread, so it need not be
/// `Send` and may hold COM state.
pub trait SystemSource {
    /// The answer for `id` is the matching [`Section`] variant. A value that alone is missing is
    /// an `Err` inside the section; an `Err` here means nothing of the section can be shown.
    fn load_section(&mut self, id: SectionId) -> Result<Section, SystemError>;
}

#[cfg(test)]
mod tests;
