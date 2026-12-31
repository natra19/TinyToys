use tt_core::perf::{
    CpuSample, DeviceId, DiskSample, GpuSample, MemorySample, NetworkSample, ProcessRecord,
    Reading, Unavailable,
};

use super::*;

const SECOND: Duration = Duration::from_secs(1);

fn process(pid: u32, name: &str, cpu_seconds: u64) -> ProcessRecord {
    ProcessRecord {
        identity: ProcessIdentity {
            pid,
            created: u64::from(pid),
        },
        name: name.into(),
        cpu_ticks: cpu_seconds * 10_000_000,
        private_working_set: 1 << 20,
        ..ProcessRecord::default()
    }
}

fn device(id: DeviceId, data: DeviceData) -> DeviceSample {
    DeviceSample {
        id,
        name: String::new(),
        data,
    }
}

fn sample(at: Instant, processes: Vec<ProcessRecord>) -> PerfSample {
    PerfSample {
        at,
        processes: Some(Ok(ProcessList {
            processes,
            facts: HashMap::new(),
            gpu: Err(Unavailable::NotReported),
            logical_processors: 4,
        })),
        totals: None,
        devices: Vec::new(),
        connections: None,
    }
}

/// A wall clock that goes with the monotonic one, unless a test moves it.
struct Time {
    start: Instant,
}

impl Time {
    fn new() -> Self {
        Self {
            start: Instant::now(),
        }
    }

    fn take(&self, recorder: &mut Recorder, seconds: u64, cpu: u64) -> Option<Record> {
        let at = self.start + SECOND * u32::try_from(seconds).unwrap();
        recorder.take(
            &sample(at, vec![process(7, "busy.exe", cpu)]),
            1_000_000 + i64::try_from(seconds).unwrap() * 1000,
        )
    }
}

#[test]
fn the_first_sample_only_sets_the_baseline_and_cpu_is_the_average_of_the_step() {
    let (time, mut recorder) = (Time::new(), Recorder::default());
    assert_eq!(time.take(&mut recorder, 0, 100), None);
    // 20 s of CPU time in 10 s on 4 processors
    let record = time.take(&mut recorder, 10, 120).unwrap();
    assert_eq!(record.time_ms, 1_010_000);
    assert_eq!(record.processes[0].cpu_percent, Some(50.0));
    assert_eq!(record.processes[0].memory_mb, Some(1));
}

#[test]
fn a_long_gap_is_a_new_baseline_and_not_one_huge_value() {
    let (time, mut recorder) = (Time::new(), Recorder::default());
    time.take(&mut recorder, 0, 0);
    assert!(
        time.take(&mut recorder, 20, 10).is_some(),
        "20 s is allowed"
    );
    assert_eq!(time.take(&mut recorder, 3620, 100_000), None, "slept");
    let next = time.take(&mut recorder, 3630, 100_004).unwrap();
    assert_eq!(next.processes[0].cpu_percent, Some(10.0));
}

#[test]
fn a_sleep_the_monotonic_clock_did_not_count_is_a_gap_too() {
    let (start, mut recorder) = (Instant::now(), Recorder::default());
    recorder.take(&sample(start, Vec::new()), 0);
    let later = sample(start + SECOND * 10, Vec::new());
    assert_eq!(recorder.take(&later, 3_600_000), None);
}

#[test]
fn a_clock_set_back_stamps_the_new_time_and_keeps_the_rate() {
    let (start, mut recorder) = (Instant::now(), Recorder::default());
    recorder.take(&sample(start, vec![process(7, "a.exe", 0)]), 9_000_000);
    let record = recorder
        .take(
            &sample(start + SECOND * 10, vec![process(7, "a.exe", 4)]),
            5_000_000,
        )
        .unwrap();
    assert_eq!(record.time_ms, 5_000_000);
    assert_eq!(record.processes[0].cpu_percent, Some(10.0));
}

#[test]
fn a_new_process_counts_all_of_its_time_and_an_unreadable_list_leaves_no_rates() {
    let (start, mut recorder) = (Instant::now(), Recorder::default());
    recorder.take(&sample(start, Vec::new()), 0);
    let new = sample(start + SECOND * 10, vec![process(9, "new.exe", 8)]);
    let record = recorder.take(&new, 10_000).unwrap();
    assert_eq!(record.processes[0].cpu_percent, Some(20.0));

    let mut unread = sample(start + SECOND * 20, Vec::new());
    unread.processes = Some(Err(Unavailable::Failed));
    assert_eq!(recorder.take(&unread, 20_000).unwrap().processes, []);
    let after = sample(start + SECOND * 30, vec![process(9, "new.exe", 800)]);
    let record = recorder.take(&after, 30_000).unwrap();
    assert_eq!(record.processes[0].cpu_percent, None);
}

fn gpu(percent: Reading<f32>) -> DeviceData {
    let none = Err(Unavailable::NotReported);
    DeviceData::Gpu(GpuSample {
        utilization: percent,
        dedicated_used: Err(Unavailable::NotReported),
        dedicated_total: Err(Unavailable::NotReported),
        temperature: none,
        power_watts: none,
        clock_mhz: Err(Unavailable::NotReported),
        fan_percent: none,
    })
}

fn disk(active: f32, read: f64) -> DeviceData {
    DeviceData::Disk(DiskSample {
        model: Err(Unavailable::NotReported),
        active_percent: Ok(active),
        read_bytes_per_s: Ok(read),
        write_bytes_per_s: Err(Unavailable::Failed),
        temperature: Err(Unavailable::NotReported),
    })
}

#[test]
fn totals_take_the_busiest_and_the_sums_and_leave_missing_values_missing() {
    let total: Reading<u64> = Ok(16 << 30);
    let devices = [
        device(
            DeviceId::Cpu,
            DeviceData::Cpu(CpuSample {
                model: Err(Unavailable::NotReported),
                total: Ok(42.0),
                per_core: Err(Unavailable::NotReported),
                clock_mhz: Err(Unavailable::NotReported),
                power_watts: Err(Unavailable::NotReported),
                temperature: Err(Unavailable::NotReported),
                fans: None,
                processes: Ok(1),
                threads: Ok(1),
                uptime: Ok(SECOND),
            }),
        ),
        device(
            DeviceId::Memory,
            DeviceData::Memory(MemorySample {
                used: Ok(8 << 30),
                total,
                available: total,
                committed: total,
                commit_limit: total,
                cached: total,
            }),
        ),
        device(DeviceId::Disk(0), disk(10.0, 100.0)),
        device(DeviceId::Disk(1), disk(70.0, 50.0)),
        device(
            DeviceId::Network(1),
            DeviceData::Network(NetworkSample {
                adapter: String::new(),
                link_bits_per_s: Err(Unavailable::NotReported),
                receive_bits_per_s: Ok(800.0),
                send_bits_per_s: Err(Unavailable::NotMeasuredYet),
            }),
        ),
        device(DeviceId::Gpu(1), gpu(Err(Unavailable::Asleep))),
        device(DeviceId::Gpu(2), gpu(Ok(33.0))),
    ];
    assert_eq!(
        totals(&devices),
        Totals {
            cpu_percent: Some(42.0),
            memory_used_mb: Some(8192),
            memory_total_mb: Some(16384),
            disk_active_percent: Some(70.0),
            disk_read_bytes_per_s: Some(150),
            disk_write_bytes_per_s: None,
            receive_bytes_per_s: Some(100),
            send_bytes_per_s: None,
            gpu_percent: Some(33.0),
        }
    );
    assert_eq!(totals(&[]), Totals::default());
}

#[test]
fn the_recorder_asks_for_nothing_that_reads_a_driver_or_opens_a_process() {
    let demand = demand();
    assert!(demand.process_snapshot && !demand.processes && !demand.connections);
    assert!(!demand.device_summaries && demand.device_details.is_none());
    assert!(!demand.firmware_zones && !demand.vendor_disks);
    let parts = demand.parts;
    assert!(!parts.cpu_heat && !parts.cpu_power && !parts.gpu_sensors && !parts.battery);
}

#[test]
fn nothing_of_a_process_but_its_image_name_reaches_the_file() {
    let (start, mut recorder) = (Instant::now(), Recorder::default());
    let secret = || vec![process(5, r"C:\sentinel-folder\tool.exe", 1)];
    recorder.take(&sample(start, secret()), 0);
    let record = recorder
        .take(&sample(start + SECOND * 10, secret()), 10_000)
        .unwrap();
    let mut bytes = Vec::new();
    crate::record::format::encode_record(&mut bytes, &record, &mut Default::default());
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("tool.exe") && !text.contains("sentinel"));
}
