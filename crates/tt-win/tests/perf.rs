//! The device sources on this PC: every value is in range or says why it is missing.
//! Device names and models are never printed.

use std::thread::sleep;
use std::time::{Duration, Instant};

use tt_core::perf::{CpuTemperature, Demand, DeviceData, DeviceId, DeviceSample, Reading};
use tt_win::perf::Sources;

const TICK: Duration = Duration::from_millis(700);

fn summaries() -> Demand {
    Demand {
        processes: true,
        device_summaries: true,
        ..Demand::default()
    }
}

fn percent(value: Reading<f32>) {
    assert!(
        value.map_or(true, |v| (0.0..=100.0).contains(&v)),
        "{value:?}"
    );
}

fn not_negative(value: Reading<f64>) {
    assert!(value.map_or(true, |v| v >= 0.0), "{value:?}");
}

fn check(sample: &DeviceSample) {
    match &sample.data {
        DeviceData::Cpu(cpu) => {
            percent(cpu.total);
            if let Ok(cores) = &cpu.per_core {
                assert!(!cores.is_empty());
                cores.iter().for_each(|&c| percent(Ok(c)));
            }
            assert!(cpu.clock_mhz.map_or(true, |m| m > 0));
            assert!(cpu.power_watts.map_or(true, |w| w > 0.0));
            if let Ok(CpuTemperature::Asus(c)) = cpu.temperature {
                assert!((1.0..=125.0).contains(&c));
            }
            assert!(cpu.processes.map_or(true, |p| p > 0));
        }
        DeviceData::Memory(memory) => {
            let (used, total) = (memory.used, memory.total);
            assert!(used.is_ok() == total.is_ok() && used.ok() <= total.ok());
        }
        DeviceData::Disk(disk) => {
            percent(disk.active_percent);
            not_negative(disk.read_bytes_per_s);
            not_negative(disk.write_bytes_per_s);
            assert!(
                disk.temperature
                    .map_or(true, |c| (1.0..=125.0).contains(&c))
            );
        }
        DeviceData::Network(network) => {
            not_negative(network.receive_bits_per_s);
            not_negative(network.send_bits_per_s);
        }
        DeviceData::Gpu(gpu) => {
            percent(gpu.utilization);
            assert!(gpu.temperature.map_or(true, |c| c > 0.0));
            assert!(gpu.power_watts.map_or(true, |w| w > 0.0));
        }
        DeviceData::Battery(battery) => {
            percent(battery.charge_percent);
            assert!(battery.rate_watts.map_or(true, |w| w > 0.0));
        }
    }
}

#[test]
fn every_device_reads_in_range_or_says_why_not() {
    let mut sources = Sources::new();
    let demand = summaries();
    sources.sample_devices(&demand);
    sleep(TICK);
    let list = sources.sample_devices(&demand);
    assert!(list.iter().any(|s| s.id == DeviceId::Cpu));
    assert!(list.iter().any(|s| s.id == DeviceId::Memory));
    assert!(list.is_sorted_by_key(|s| kind(s.id)));
    for sample in &list {
        check(sample);
        let details = Demand {
            device_details: Some(sample.id),
            ..demand
        };
        sources.release(&details);
        sources.sample_devices(&details);
        sleep(TICK);
        let again = sources.sample_devices(&details);
        again.iter().for_each(check);
        assert!(again.iter().any(|s| s.id == sample.id));
    }
    sources.release(&Demand::default());
}

fn kind(id: DeviceId) -> u8 {
    match id {
        DeviceId::Cpu => 0,
        DeviceId::Memory => 1,
        DeviceId::Disk(_) => 2,
        DeviceId::Network(_) => 3,
        DeviceId::Gpu(_) => 4,
        DeviceId::Battery => 5,
    }
}

#[test]
fn totals_and_gpu_processes_read() {
    let mut sources = Sources::new();
    sources.sample_totals();
    let _ = sources.sample_gpu_processes();
    sleep(TICK);
    let totals = sources.sample_totals();
    percent(totals.cpu_percent);
    assert!(totals.memory_used.map_or(true, |used| used > 0));
    if let (Ok(used), Ok(total)) = (totals.memory_used, totals.memory_total) {
        assert!(used < total);
    }
    if let Ok(processes) = sources.sample_gpu_processes() {
        for engines in processes.values() {
            engines.values().for_each(|&v| percent(Ok(v)));
        }
    }
    sources.retry();
    sources.release(&Demand::default());
}

/// Run with `--nocapture` for the cost of opening and of one tick.
#[test]
fn cost_of_opening_and_of_one_tick() {
    let mut sources = Sources::new();
    let tick = |sources: &mut Sources, demand: &Demand| {
        let start = Instant::now();
        let devices = sources.sample_devices(demand);
        let _ = sources.sample_gpu_processes();
        sources.sample_totals();
        (start.elapsed(), devices)
    };
    let (open, devices) = tick(&mut sources, &summaries());
    sleep(TICK);
    let (summary, _) = tick(&mut sources, &summaries());
    println!(
        "open {open:?}, summary tick {summary:?}, {} devices",
        devices.len()
    );
    for device in &devices {
        let demand = Demand {
            device_details: Some(device.id),
            ..summaries()
        };
        sources.release(&demand);
        let (first, _) = tick(&mut sources, &demand);
        sleep(TICK);
        let (next, list) = tick(&mut sources, &demand);
        println!(
            "details kind {}: first {first:?}, next {next:?}",
            kind(device.id)
        );
        for sample in list.iter().filter(|s| s.id == device.id) {
            println!("  missing: {:?}", missing(sample));
        }
    }
    let start = Instant::now();
    sources.release(&Demand::default());
    println!("release {:?}", start.elapsed());
}

/// The names of the values that are missing, with the reason. No values, no names.
fn missing(sample: &DeviceSample) -> Vec<String> {
    let text = format!("{:?}", sample.data);
    text.split(", ")
        .filter(|part| part.contains("Err("))
        .map(str::to_owned)
        .collect()
}
