use tt_core::perf::ProcessIdentity;

use super::*;

const MB: u64 = 1 << 20;

fn sample(name: &str, cpu: Option<f32>, memory: Option<u64>) -> ProcessSample<'_> {
    ProcessSample {
        name,
        cpu_percent: cpu,
        memory_bytes: memory.map(|megabytes| megabytes * MB),
    }
}

fn names(top: &[ProcessUse]) -> Vec<&str> {
    top.iter().map(|process| &*process.name).collect()
}

#[test]
fn processes_are_summed_by_image_name() {
    let top = top_processes([
        sample("chrome.exe", Some(1.5), Some(100)),
        sample("Chrome.exe", Some(2.0), None),
        sample("chrome.exe", None, Some(50)),
    ]);

    assert_eq!(top.len(), 1);
    assert_eq!(&*top[0].name, "chrome.exe");
    assert_eq!(top[0].count, 3);
    assert_eq!(top[0].cpu_percent, Some(3.5));
    assert_eq!(top[0].memory_mb, Some(150));
}

#[test]
fn a_value_no_process_has_is_missing_not_zero() {
    let top = top_processes([
        sample("a.exe", None, Some(2)),
        sample("a.exe", None, Some(2)),
        sample("b.exe", Some(1.0), None),
        sample("unread.exe", None, None),
    ]);

    // A name with neither value ranks nowhere.
    assert_eq!(names(&top), ["b.exe", "a.exe"]);
    assert_eq!((top[0].cpu_percent, top[0].memory_mb), (Some(1.0), None));
    assert_eq!((top[1].cpu_percent, top[1].memory_mb), (None, Some(4)));
}

#[test]
fn the_top_five_by_cpu_and_by_memory_are_joined() {
    let all: Vec<String> = (0..20).map(|at| format!("p{at:02}.exe")).collect();
    // CPU falls and memory rises with the number.
    let samples = all.iter().zip(0u16..).map(|(name, at)| {
        sample(
            name,
            Some(f32::from(20 - at)),
            Some(u64::from(at) * 10 + 10),
        )
    });

    let top = top_processes(samples);

    assert_eq!(
        names(&top),
        [
            "p00.exe", "p01.exe", "p02.exe", "p03.exe", "p04.exe", "p15.exe", "p16.exe", "p17.exe",
            "p18.exe", "p19.exe"
        ]
    );
}

#[test]
fn a_name_in_both_lists_appears_once() {
    let top = top_processes([
        sample("busy.exe", Some(90.0), Some(9_000)),
        sample("idle.exe", Some(0.0), Some(1)),
    ]);

    assert_eq!(names(&top), ["busy.exe", "idle.exe"]);
}

#[test]
fn the_idle_process_and_nameless_ones_are_left_out() {
    let mut idle = ProcessRecord {
        identity: ProcessIdentity { pid: 0, created: 0 },
        name: "System Idle Process".into(),
        ..ProcessRecord::default()
    };
    assert!(ProcessSample::from_record(&idle, Some(95.0)).is_none());

    idle.identity.pid = 8;
    idle.name = String::new();
    idle.private_working_set = 3 * MB + MB / 2;
    let kept = ProcessSample::from_record(&idle, Some(1.0)).expect("sample");
    assert_eq!(kept.memory_bytes, Some(idle.private_working_set));
    assert!(top_processes([kept]).is_empty());
}
