//! One struct per section, with the fields of the spec's "Fields shown" column and no others.
//! A missing value is a [`Reading`] error; a section with nothing to list has an empty list.

use std::fmt;

use crate::perf::Reading;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activation {
    Genuine,
    NotGenuine,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tpm {
    /// The specification version, for example `2.0`.
    Version(String),
    NotPresent,
}

#[derive(Clone, PartialEq)]
pub struct WindowsInfo {
    /// For example `Windows 11 Pro`.
    pub edition: Reading<String>,
    /// For example `24H2`.
    pub version: Reading<String>,
    /// For example `26100.2314`.
    pub build: Reading<String>,
    pub activation: Reading<Activation>,
    pub tpm: Reading<Tpm>,
    /// Whether Secure Boot is on.
    pub secure_boot: Reading<bool>,
    /// The day this installation was made, `YYYY-MM-DD`.
    pub installed: Reading<String>,
    /// Since Windows last started.
    pub uptime_seconds: Reading<u64>,
    /// **Identifies the PC:** shown only, never logged or copied.
    pub device_name: Reading<String>,
    /// For example `64-bit (x64)`.
    pub architecture: Reading<String>,
    /// The display language, in English.
    pub language: Reading<String>,
}

/// Without the device name.
impl fmt::Debug for WindowsInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WindowsInfo")
            .field("edition", &self.edition)
            .field("build", &self.build)
            .finish_non_exhaustive()
    }
}

/// Bytes of cache of each level, added over all cores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caches {
    pub l1: u64,
    pub l2: u64,
    pub l3: u64,
}

/// The two kinds of cores of a hybrid processor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HybridCores {
    pub performance: u32,
    pub efficiency: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProcessorInfo {
    pub name: Reading<String>,
    pub cores: Reading<u32>,
    pub logical_processors: Reading<u32>,
    pub base_clock_mhz: Reading<u32>,
    pub architecture: Reading<String>,
    /// For example `Family 6, model 154, stepping 3`.
    pub signature: Reading<String>,
    pub caches: Reading<Caches>,
    /// `None` where all cores are alike.
    pub hybrid: Option<HybridCores>,
    /// The notable instruction sets it has; empty where they are not known.
    pub instruction_sets: Vec<String>,
    /// Whether virtualisation is turned on.
    pub virtualization: Reading<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MotherboardInfo {
    pub maker: Reading<String>,
    pub model: Reading<String>,
    pub bios_version: Reading<String>,
    /// As the firmware writes it.
    pub bios_date: Reading<String>,
    pub board_version: Reading<String>,
    pub bios_maker: Reading<String>,
    /// `UEFI` or `Legacy`.
    pub bios_mode: Reading<String>,
    /// Who made the PC, and the model they sell it as.
    pub pc_maker: Reading<String>,
    pub pc_model: Reading<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MemorySlot {
    /// Bytes.
    pub size: Reading<u64>,
    /// For example `DDR5`.
    pub kind: Reading<String>,
    /// Megatransfers per second, as set up now.
    pub speed_mts: Reading<u32>,
    /// What the module is made for.
    pub rated_mts: Reading<u32>,
    pub maker: Reading<String>,
    pub part_number: Reading<String>,
    /// For example `SODIMM`.
    pub form_factor: Reading<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MemoryInfo {
    /// Bytes.
    pub total: Reading<u64>,
    /// What Windows can use of it, in bytes.
    pub usable: Reading<u64>,
    /// The filled slots.
    pub slots: Reading<Vec<MemorySlot>>,
    pub free_slots: Reading<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GraphicsAdapter {
    pub name: String,
    /// Bytes.
    pub dedicated_memory: Reading<u64>,
    pub driver_version: Reading<String>,
    /// `YYYY-MM-DD`.
    pub driver_date: Reading<String>,
    /// The model names of the displays it drives.
    pub displays: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GraphicsInfo {
    pub adapters: Vec<GraphicsAdapter>,
}

/// Pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resolution {
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hdr {
    On,
    Off,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    /// The monitor's model name from its EDID.
    pub name: Reading<String>,
    /// The diagonal in inches, from the EDID size.
    pub size_inches: Reading<f32>,
    pub resolution: Reading<Resolution>,
    pub refresh_hz: Reading<f32>,
    pub scale_percent: Reading<u32>,
    /// Not reported on builds that cannot tell.
    pub hdr: Reading<Hdr>,
    /// For example `HDMI` or `Built-in`.
    pub connection: Reading<String>,
    /// Bits per colour channel.
    pub color_depth_bits: Reading<u32>,
    pub primary: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DisplaysInfo {
    pub displays: Vec<Display>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskKind {
    Ssd,
    Hdd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskHealth {
    Healthy,
    Warning,
    Unhealthy,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PhysicalDisk {
    pub model: Reading<String>,
    /// Bytes.
    pub size: Reading<u64>,
    pub kind: Reading<DiskKind>,
    /// For example `NVMe` or `USB`.
    pub bus: Reading<String>,
    pub health: Reading<DiskHealth>,
    /// Percent of the rated endurance used.
    pub wear_percent: Reading<u8>,
    pub temperature_celsius: Reading<f32>,
    pub firmware: Reading<String>,
    /// The volumes with a drive letter that start on this disk.
    pub volumes: Vec<Volume>,
}

/// A volume with a drive letter. Its label, which the user can change, is not read.
#[derive(Clone, Debug, PartialEq)]
pub struct Volume {
    pub letter: char,
    /// Whether Windows runs from it.
    pub system: bool,
    pub file_system: Reading<String>,
    /// Bytes.
    pub total: Reading<u64>,
    /// Bytes.
    pub free: Reading<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StorageInfo {
    pub disks: Vec<PhysicalDisk>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkKind {
    Ethernet,
    WiFi,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkState {
    Connected,
    Disconnected,
}

/// A physical adapter. The connection name, which the user can change, is not read.
/// The addresses identify the PC: they are shown only, never logged or copied.
#[derive(Clone, PartialEq)]
pub struct NetworkAdapter {
    /// The driver's adapter description, never the connection name.
    pub description: String,
    pub kind: NetworkKind,
    pub state: Reading<LinkState>,
    /// Bits per second.
    pub link_speed_bps: Reading<u64>,
    /// The hardware (MAC) address, `00-11-22-33-44-55`.
    pub mac: Reading<String>,
    pub ipv4: Vec<String>,
    pub ipv6: Vec<String>,
    pub gateways: Vec<String>,
    pub dns: Vec<String>,
    pub driver_version: Reading<String>,
    /// `YYYY-MM-DD`.
    pub driver_date: Reading<String>,
}

/// Without any address.
impl fmt::Debug for NetworkAdapter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NetworkAdapter")
            .field("kind", &self.kind)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NetworkInfo {
    pub adapters: Vec<NetworkAdapter>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioDirection {
    Output,
    Input,
}

/// An active endpoint.
#[derive(Clone, PartialEq)]
pub struct AudioDevice {
    /// **User-renamable:** shown only, never logged or copied.
    pub name: String,
    pub direction: AudioDirection,
    pub is_default: bool,
    /// The adapter's driver: its description and version. Never an endpoint name.
    pub adapter_driver: Reading<String>,
}

/// Without the endpoint name.
impl fmt::Debug for AudioDevice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AudioDevice")
            .field("direction", &self.direction)
            .field("is_default", &self.is_default)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioInfo {
    pub devices: Vec<AudioDevice>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Camera {
    /// The device description.
    pub name: String,
    pub driver: Reading<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CamerasInfo {
    pub cameras: Vec<Camera>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BluetoothAdapter {
    /// The device description, never the radio name (which is the computer name).
    pub name: String,
}

#[derive(Clone, PartialEq)]
pub struct PairedDevice {
    /// **User-renamable:** shown only, never logged or copied.
    pub name: String,
}

/// Without the name.
impl fmt::Debug for PairedDevice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PairedDevice(..)")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BluetoothInfo {
    pub adapters: Vec<BluetoothAdapter>,
    pub paired: Reading<Vec<PairedDevice>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BatteryCapacity {
    /// Milliwatt-hours.
    pub design_mwh: Reading<u64>,
    pub full_mwh: Reading<u64>,
    /// Percent of the design capacity lost.
    pub wear_percent: Reading<f32>,
    pub cycles: Reading<u32>,
    /// For example `Lithium-ion`.
    pub chemistry: Reading<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatteryPower {
    OnBattery,
    Charging,
    PluggedIn,
}

/// Empty on a PC without a battery: the section is then hidden.
#[derive(Clone, Debug, PartialEq)]
pub struct BatteryInfo {
    pub batteries: Vec<BatteryCapacity>,
    /// The charge of all batteries together.
    pub charge_percent: Reading<f32>,
    pub power: Reading<BatteryPower>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FanKind {
    Cpu,
    Gpu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FanSpeed {
    /// From the ASUS driver.
    Rpm(u32),
    /// The requested speed a GPU driver reports.
    Percent(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fan {
    pub kind: FanKind,
    pub speed: Reading<FanSpeed>,
}

/// The ASUS fans and the GPU fan where the driver reports it; empty when there is neither.
/// A sleeping GPU is not woken to read its fan.
#[derive(Clone, Debug, PartialEq)]
pub struct CoolingInfo {
    pub fans: Vec<Fan>,
}

#[derive(Clone, PartialEq)]
pub struct ProblemDevice {
    /// The device description, not a friendly name. Never logged.
    pub name: String,
    pub code: u32,
}

/// Without the name.
impl fmt::Debug for ProblemDevice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProblemDevice")
            .field("code", &self.code)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProblemDevicesInfo {
    pub devices: Vec<ProblemDevice>,
}
