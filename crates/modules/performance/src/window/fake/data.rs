//! Made-up processes and devices.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tt_core::perf::*;

use super::Rig;

pub(crate) const GIB: u64 = 1 << 30;
pub(crate) const MIB: u64 = 1 << 20;

pub(crate) fn identity(pid: u32) -> ProcessIdentity {
    ProcessIdentity {
        pid,
        // 2026-12-27 in FILETIME ticks
        created: 134_427_168_000_000_000 + u64::from(pid),
    }
}

/// One made-up process: name, description, memory in MiB, CPU share to reach on the next
/// sample, and what may be done to it.
pub(crate) struct Made {
    pub(crate) pid: u32,
    pub(crate) name: &'static str,
    pub(crate) description: &'static str,
    pub(crate) memory: u64,
    pub(crate) cpu: f32,
    pub(crate) window: bool,
    pub(crate) lock: Lock,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Lock {
    Open,
    Critical,
    Protected,
}

const fn made(
    pid: u32,
    name: &'static str,
    description: &'static str,
    memory: u64,
    cpu: f32,
) -> Made {
    Made {
        pid,
        name,
        description,
        memory,
        cpu,
        window: false,
        lock: Lock::Open,
    }
}

pub(crate) fn processes() -> Vec<Made> {
    let mut all = vec![
        made(4, "System", "", 4, 1.7),
        made(1188, "svchost.exe", "Sample Service Host", 130, 1.5),
        made(
            4128,
            "sample.exe",
            "Sample 3D application with a long description to check how names are cut",
            2600,
            6.9,
        ),
        made(7344, "builder.exe", "Sample Builder", 63, 0.7),
        made(9100, "browser.exe", "Sample Browser", 900, 4.0),
        made(9104, "browser.exe", "Sample Browser", 300, 2.0),
        made(9108, "browser.exe", "Sample Browser", 200, 1.2),
        made(10236, "writer.exe", "Sample Writer", 245, 0.4),
    ];
    all[0].lock = Lock::Critical;
    all[1].lock = Lock::Protected;
    all[2].window = true;
    all[4].window = true;
    all[7].window = true;
    all
}

/// The list of `made` after `tick` seconds, so that two calls give the CPU shares.
pub(crate) fn list(made: &[Made], tick: u64) -> ProcessList {
    let processors = 4;
    let mut records = Vec::new();
    let mut facts = HashMap::new();
    for m in made {
        let id = identity(m.pid);
        records.push(ProcessRecord {
            identity: id,
            parent_pid: 7344,
            session_id: 1,
            name: m.name.to_owned(),
            cpu_ticks: (f64::from(m.cpu) / 100.0 * f64::from(processors) * 1e7) as u64 * tick,
            private_working_set: m.memory * MIB,
            working_set: m.memory * MIB * 2,
            commit: m.memory * MIB,
            private_bytes: m.memory * MIB,
            io_read_bytes: u64::from(m.pid) * 100 * tick,
            io_write_bytes: 0,
            threads: 12,
            handles: 300,
            base_priority: 8,
            has_window: m.window,
            not_responding: false,
        });
        let protected = Err(Unavailable::Protected);
        let path = PathBuf::from(format!(r"C:\Program Files\Sample\{}", m.name));
        facts.insert(
            id,
            Arc::new(ProcessFacts {
                path: match m.lock {
                    Lock::Open => Ok(path),
                    _ => Err(Unavailable::Protected),
                },
                description: (!m.description.is_empty()).then(|| m.description.to_owned()),
                account: Ok(Account::You),
                elevated: Ok(false),
                critical: m.lock == Lock::Critical,
                access: if m.lock == Lock::Open {
                    Ok(())
                } else {
                    protected
                },
            }),
        );
    }
    ProcessList {
        processes: records,
        facts,
        gpu: Ok(HashMap::from([(
            4128,
            GpuEngines::from([("3D".to_owned(), 60.0)]),
        )])),
        logical_processors: processors,
    }
}

impl Rig {
    /// Two samples of the made-up processes, so that rates exist.
    pub(crate) fn fill(&self) {
        let made = processes();
        self.processes(list(&made, 1));
        self.processes(list(&made, 2));
    }
}

pub(crate) fn device(id: DeviceId, name: &str, data: DeviceData) -> DeviceSample {
    DeviceSample {
        id,
        name: name.to_owned(),
        data,
    }
}

/// A wavy value for graphs.
pub(crate) fn wave(step: u64, seed: u64) -> f32 {
    let t = (step + seed * 7) as f32;
    (0.45 + 0.3 * (t * 0.23).sin() + 0.15 * (t * 0.71).sin()).clamp(0.02, 0.98)
}

pub(crate) fn cpu(step: u64, cores: usize) -> DeviceSample {
    device(
        DeviceId::Cpu,
        "CPU",
        DeviceData::Cpu(CpuSample {
            model: Ok("Example 12-Core Processor".to_owned()),
            total: Ok(wave(step, 0) * 100.0),
            per_core: Ok((0..cores).map(|c| wave(step, c as u64) * 100.0).collect()),
            clock_mhz: Ok(4100),
            power_watts: Ok(wave(step, 2) * 60.0),
            temperature: Ok(CpuTemperature::ThermalZones(vec![ThermalZone {
                name: "Zone A".to_owned(),
                celsius: 45.0 + wave(step, 3) * 25.0,
            }])),
            fans: None,
            processes: Ok(212),
            threads: Ok(3120),
            uptime: Ok(Duration::from_secs(93_784)),
        }),
    )
}

pub(crate) fn gpu(step: u64, asleep: bool) -> DeviceSample {
    fn read<T>(asleep: bool, value: T) -> Reading<T> {
        if asleep {
            Err(Unavailable::Asleep)
        } else {
            Ok(value)
        }
    }
    device(
        DeviceId::Gpu(1),
        "GPU 0",
        DeviceData::Gpu(GpuSample {
            utilization: read(asleep, wave(step, 4) * 100.0),
            dedicated_used: read(asleep, 2 * GIB),
            dedicated_total: read(asleep, 6 * GIB),
            temperature: Err(Unavailable::NoGpuTemperature),
            power_watts: read(asleep, 21.5),
            clock_mhz: read(asleep, 1500),
            fan_percent: Err(Unavailable::NotReported),
        }),
    )
}

pub(crate) fn devices(step: u64) -> Vec<DeviceSample> {
    vec![
        cpu(step, 12),
        device(
            DeviceId::Memory,
            "Memory",
            DeviceData::Memory(MemorySample {
                used: Ok(9 * GIB + (wave(step, 5) * GIB as f32) as u64),
                total: Ok(16 * GIB),
                available: Ok(6 * GIB),
                committed: Ok(11 * GIB),
                commit_limit: Ok(29 * GIB),
                cached: Ok(4 * GIB),
            }),
        ),
        device(
            DeviceId::Disk(0),
            "Disk 0 (C:)",
            DeviceData::Disk(DiskSample {
                model: Ok("Example NVMe SSD 1 TB".to_owned()),
                active_percent: Ok(wave(step, 6) * 30.0),
                read_bytes_per_s: Ok(f64::from(wave(step, 7)) * 40.0 * MIB as f64),
                write_bytes_per_s: Ok(f64::from(wave(step, 8)) * 8.0 * MIB as f64),
                temperature: Err(Unavailable::NoDiskTemperature),
            }),
        ),
        device(
            DeviceId::Network(7),
            "Wi-Fi",
            DeviceData::Network(NetworkSample {
                adapter: "Example Wireless adapter".to_owned(),
                link_bits_per_s: Ok(866_000_000),
                receive_bits_per_s: Ok(f64::from(wave(step, 9)) * 9e6),
                send_bits_per_s: Ok(f64::from(wave(step, 10)) * 2e6),
            }),
        ),
        gpu(step, false),
        device(
            DeviceId::Battery,
            "Battery",
            DeviceData::Battery(BatterySample {
                charge_percent: Ok(76.0),
                state: Ok(BatteryState::Idle),
                rate_watts: Err(Unavailable::NotReported),
                design_mwh: Ok(80_000),
                full_mwh: Ok(72_000),
                cycles: Ok(143),
            }),
        ),
    ]
}
