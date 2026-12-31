use super::*;
use crate::fixtures::{id, process_list, record};

fn working(pid: u32, cpu_seconds: u64, read: u64, written: u64) -> ProcessRecord {
    ProcessRecord {
        cpu_ticks: cpu_seconds * 10_000_000,
        io_read_bytes: read,
        io_write_bytes: written,
        ..record(pid, "a.exe")
    }
}

fn after(before: &[ProcessRecord], now: Vec<ProcessRecord>, seconds: u64) -> ProcessRates {
    let start = Instant::now();
    let previous = Previous {
        processes: before,
        at: start,
    };
    let current = process_list(now);
    let at = start + Duration::from_secs(seconds);
    process_rates(Some(previous), &current, at)[&id(7)]
}

#[test]
fn cpu_is_divided_by_elapsed_time_and_processors() {
    let rates = after(&[working(7, 1, 100, 0)], vec![working(7, 5, 300, 200)], 2);
    assert_eq!(rates.cpu_percent, Ok(50.0));
    assert_eq!(rates.io_bytes_per_s, Ok(200.0));
}

#[test]
fn cpu_is_clamped_and_falling_counters_give_zero() {
    let rates = after(&[working(7, 0, 0, 0)], vec![working(7, 100, 0, 0)], 1);
    assert_eq!(rates.cpu_percent, Ok(100.0));
    let rates = after(&[working(7, 9, 9, 9)], vec![working(7, 1, 1, 1)], 1);
    assert_eq!(rates.cpu_percent, Ok(0.0));
    assert_eq!(rates.io_bytes_per_s, Ok(0.0));
}

#[test]
fn a_reused_pid_has_no_rate() {
    let mut old = working(7, 1, 0, 0);
    old.identity.created = 1;
    let rates = after(&[old], vec![working(7, 2, 0, 0)], 1);
    assert_eq!(rates.cpu_percent, Err(Unavailable::NotMeasuredYet));
    assert_eq!(rates.io_bytes_per_s, Err(Unavailable::NotMeasuredYet));
}

#[test]
fn no_elapsed_time_or_a_clock_step_back_gives_no_rate() {
    let rates = after(&[working(7, 1, 0, 0)], vec![working(7, 2, 0, 0)], 0);
    assert_eq!(rates.cpu_percent, Err(Unavailable::NotMeasuredYet));
    let at = Instant::now();
    let before = [working(7, 1, 0, 0)];
    let previous = Previous {
        processes: &before,
        at: at + Duration::from_secs(5),
    };
    let current = process_list(vec![working(7, 2, 0, 0)]);
    let rates = process_rates(Some(previous), &current, at)[&id(7)];
    assert_eq!(rates.cpu_percent, Err(Unavailable::NotMeasuredYet));
}

#[test]
fn gpu_shows_the_busiest_engine_type_and_its_failure() {
    let mut current = process_list(vec![record(7, "a.exe"), record(8, "b.exe")]);
    let engines = GpuEngines::from([("3D".to_owned(), 30.0), ("Copy".to_owned(), 55.0)]);
    current.gpu = Ok(HashMap::from([(7, engines)]));
    let rates = process_rates(None, &current, Instant::now());
    assert_eq!(rates[&id(7)].gpu_percent, Ok(55.0));
    assert_eq!(rates[&id(8)].gpu_percent, Ok(0.0));
    current.gpu = Err(Unavailable::Failed);
    let rates = process_rates(None, &current, Instant::now());
    assert_eq!(rates[&id(7)].gpu_percent, Err(Unavailable::Failed));
}
