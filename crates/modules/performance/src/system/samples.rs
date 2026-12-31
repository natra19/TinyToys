//! Made-up sections. Every field that must never be copied holds `SENTINEL`.

use tt_core::perf::Unavailable;
use tt_core::perf::system::*;

use super::state::SystemState;

pub(crate) const SENTINEL: &str = "SECRET";

pub(crate) fn section(id: SectionId) -> Section {
    match id {
        SectionId::Windows => Section::Windows(WindowsInfo {
            edition: Ok("Windows 11 Pro".into()),
            version: Ok("24H2".into()),
            build: Ok("26100.1".into()),
            activation: Ok(Activation::Genuine),
            tpm: Ok(Tpm::Version("2.0".into())),
            secure_boot: Err(Unavailable::NotReported),
            installed: Ok("2025-03-02".into()),
            uptime_seconds: Ok(3 * 86_400 + 4 * 3_600),
            device_name: Ok(format!("{SENTINEL}-PC")),
            architecture: Ok("64-bit (x64)".into()),
            language: Ok("English (United States)".into()),
        }),
        SectionId::Processor => Section::Processor(ProcessorInfo {
            name: Ok("Example(R) Core(TM) 6-core processor @ 3.30GHz".into()),
            cores: Ok(6),
            logical_processors: Ok(12),
            base_clock_mhz: Ok(3300),
            architecture: Ok("64-bit (x64)".into()),
            signature: Ok("Family 6, model 154, stepping 3".into()),
            caches: Ok(Caches {
                l1: 480 << 10,
                l2: 3 << 20,
                l3: 16 << 20,
            }),
            hybrid: Some(HybridCores {
                performance: 4,
                efficiency: 2,
            }),
            instruction_sets: vec!["SSE4.2".into(), "AES".into(), "AVX".into(), "AVX2".into()],
            virtualization: Ok(true),
        }),
        SectionId::Motherboard => Section::Motherboard(MotherboardInfo {
            maker: Ok("Example Inc.".into()),
            model: Ok("EX507".into()),
            bios_version: Ok("312".into()),
            bios_date: Ok("2026-08-14".into()),
            board_version: Ok("1.0".into()),
            bios_maker: Ok("Example Firmware".into()),
            bios_mode: Ok("UEFI".into()),
            pc_maker: Ok("Example Computer Inc.".into()),
            pc_model: Ok("Example Book 15".into()),
        }),
        SectionId::Memory => Section::Memory(memory()),
        SectionId::Graphics => Section::Graphics(GraphicsInfo {
            adapters: vec![gpu("Example GPU", 6 << 30), gpu("Example iGPU", 1 << 29)],
        }),
        SectionId::Displays => Section::Displays(DisplaysInfo {
            displays: vec![display()],
        }),
        SectionId::Storage => Section::Storage(StorageInfo {
            disks: vec![disk(1 << 40, 'C', true), disk(1 << 39, 'D', false)],
        }),
        SectionId::Network => Section::Network(NetworkInfo {
            adapters: vec![wifi(), ethernet()],
        }),
        SectionId::Audio => Section::Audio(AudioInfo {
            devices: vec![
                audio(AudioDirection::Output, true),
                audio(AudioDirection::Input, false),
            ],
        }),
        SectionId::Cameras => Section::Cameras(CamerasInfo {
            cameras: vec![Camera {
                name: "Example webcam".into(),
                driver: Ok("10.0.1".into()),
            }],
        }),
        SectionId::Bluetooth => Section::Bluetooth(BluetoothInfo {
            adapters: vec![BluetoothAdapter {
                name: "Example Bluetooth adapter".into(),
            }],
            paired: Ok(vec![PairedDevice {
                name: format!("{SENTINEL} earbuds"),
            }]),
        }),
        SectionId::Battery => Section::Battery(BatteryInfo {
            batteries: vec![BatteryCapacity {
                design_mwh: Ok(76_000),
                full_mwh: Ok(58_000),
                wear_percent: Ok(24.0),
                cycles: Ok(212),
                chemistry: Ok("Lithium-ion".into()),
            }],
            charge_percent: Ok(82.0),
            power: Ok(BatteryPower::Charging),
        }),
        SectionId::Cooling => Section::Cooling(CoolingInfo {
            fans: vec![Fan {
                kind: FanKind::Cpu,
                speed: Ok(FanSpeed::Rpm(2900)),
            }],
        }),
        SectionId::ProblemDevices => Section::ProblemDevices(ProblemDevicesInfo {
            devices: vec![ProblemDevice {
                name: "Unknown USB device".into(),
                code: 43,
            }],
        }),
    }
}

pub(crate) fn memory() -> MemoryInfo {
    let slot = MemorySlot {
        size: Ok(8 << 30),
        kind: Ok("DDR4".into()),
        speed_mts: Ok(3200),
        maker: Err(Unavailable::NotReported),
        rated_mts: Ok(3200),
        part_number: Ok("EX-8G-3200".into()),
        form_factor: Ok("SODIMM".into()),
    };
    MemoryInfo {
        total: Ok(16 << 30),
        usable: Ok((16 << 30) - (200 << 20)),
        slots: Ok(vec![slot.clone(), slot]),
        free_slots: Ok(0),
    }
}

pub(crate) fn gpu(name: &str, memory: u64) -> GraphicsAdapter {
    GraphicsAdapter {
        name: name.into(),
        dedicated_memory: Ok(memory),
        driver_version: Ok("32.0.1".into()),
        driver_date: Ok("2026-11-18".into()),
        displays: Vec::new(),
    }
}

fn display() -> Display {
    Display {
        name: Ok("EXM2400".into()),
        size_inches: Ok(23.8),
        resolution: Ok(Resolution {
            width: 2560,
            height: 1440,
        }),
        refresh_hz: Ok(59.94),
        scale_percent: Ok(100),
        hdr: Ok(Hdr::Off),
        connection: Ok("DisplayPort".into()),
        color_depth_bits: Ok(8),
        primary: true,
    }
}

fn disk(size: u64, letter: char, system: bool) -> PhysicalDisk {
    PhysicalDisk {
        model: Ok("Example NVMe SSD".into()),
        size: Ok(size),
        kind: Ok(DiskKind::Ssd),
        bus: Ok("NVMe".into()),
        health: Ok(DiskHealth::Healthy),
        wear_percent: Ok(3),
        temperature_celsius: Ok(34.0),
        firmware: Ok("2B4QFXO7".into()),
        volumes: vec![Volume {
            letter,
            system,
            file_system: Ok("NTFS".into()),
            total: Ok(size - (1 << 30)),
            free: Ok(size / 4),
        }],
    }
}

/// A disk behind a vendor's driver that may not be asked.
pub(crate) fn vendor_disk() -> PhysicalDisk {
    let blocked = Unavailable::DiskDriver;
    PhysicalDisk {
        health: Err(blocked),
        wear_percent: Err(blocked),
        temperature_celsius: Err(blocked),
        bus: Ok("RAID".into()),
        ..disk(1 << 40, 'C', true)
    }
}

pub(crate) fn wifi() -> NetworkAdapter {
    NetworkAdapter {
        description: "Example Wireless adapter".into(),
        kind: NetworkKind::WiFi,
        state: Ok(LinkState::Connected),
        link_speed_bps: Ok(866_000_000),
        mac: Ok(format!("{SENTINEL}-MAC")),
        ipv4: vec![format!("{SENTINEL}-V4")],
        ipv6: vec![format!("{SENTINEL}-V6")],
        gateways: vec![format!("{SENTINEL}-GW")],
        dns: vec![format!("{SENTINEL}-DNS")],
        driver_version: Ok("22.10.0".into()),
        driver_date: Ok("2026-05-09".into()),
    }
}

fn ethernet() -> NetworkAdapter {
    NetworkAdapter {
        description: "Example Ethernet controller".into(),
        kind: NetworkKind::Ethernet,
        state: Ok(LinkState::Disconnected),
        link_speed_bps: Err(Unavailable::NotReported),
        ipv4: Vec::new(),
        ipv6: Vec::new(),
        gateways: Vec::new(),
        dns: Vec::new(),
        ..wifi()
    }
}

fn audio(direction: AudioDirection, is_default: bool) -> AudioDevice {
    AudioDevice {
        name: format!("{SENTINEL} headphones"),
        direction,
        is_default,
        adapter_driver: Ok("Example Audio 6.0".into()),
    }
}

/// Every section answered.
pub(crate) fn loaded() -> SystemState {
    let mut state = SystemState::default();
    let request = state.refresh();
    for id in request.sections {
        state.receive(request.generation, id, Ok(section(id)));
    }
    state
}
