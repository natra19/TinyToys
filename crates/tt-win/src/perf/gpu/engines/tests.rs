use super::*;

const LUID: u64 = 0x0001_0000_0892;

fn name(pid: u32, eng: u32, kind: &str) -> String {
    format!("pid_{pid}_luid_0x00000001_0x00000892_phys_0_eng_{eng}_engtype_{kind}")
}

fn sample() -> Items {
    vec![
        (name(4, 0, "3D"), Some(30.0)),
        (name(4, 1, "3D"), Some(20.0)),
        (name(4, 2, "Copy"), Some(5.0)),
        (name(8, 0, "3D"), Some(90.0)),
        (name(8, 2, "Copy"), Some(0.0)),
        (name(9, 0, "3D"), None),
    ]
}

#[test]
fn a_process_gets_the_sum_per_engine_type() {
    let found = per_process(&sample());
    assert_eq!(found.len(), 2);
    assert_eq!(found[&4]["3D"], 50.0);
    assert_eq!(found[&4]["Copy"], 5.0);
    assert!(!found[&8].contains_key("Copy"));
}

#[test]
fn an_adapter_shows_its_busiest_engine_capped() {
    assert_eq!(busiest(&sample(), LUID), Some(100.0));
    assert_eq!(busiest(&sample(), 7), None);
    assert_eq!(loaded(&sample()), HashSet::from([LUID]));
}

#[test]
fn memory_adds_the_physical_adapters_of_one_luid() {
    let items = vec![
        ("luid_0x00000001_0x00000892_phys_0".to_owned(), Some(10.0)),
        ("luid_0x00000001_0x00000892_phys_1".to_owned(), Some(5.0)),
        ("luid_0x00000000_0x00000892_phys_0".to_owned(), Some(99.0)),
    ];
    assert_eq!(memory(&items, LUID), Some(15.0));
    assert_eq!(memory(&items, 3), None);
}

#[test]
fn malformed_names_are_skipped() {
    for bad in [
        "",
        "_Total",
        "pid_",
        "pid_x_luid_0x0_0x1_phys_0_eng_0_engtype_3D",
        "pid_1_luid_0x0",
        "pid_1_luid_12_34_phys_0_eng_0_engtype_3D",
        "pid_1_luid_0x0_0x1_phys_0_eng_0",
    ] {
        assert_eq!(engine(bad), None, "{bad}");
    }
    assert_eq!(
        engine("pid_1_luid_0x0_0x1_phys_0_eng_0_engtype_").map(|e| e.kind),
        Some("Other")
    );
}
