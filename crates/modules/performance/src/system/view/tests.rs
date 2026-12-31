use tt_core::perf::Unavailable;

use super::*;
use crate::system::samples::{section, vendor_disk};

fn text(section: &Section) -> Vec<String> {
    groups(section)
        .into_iter()
        .flat_map(|group| {
            let missing = group.missing_line(false);
            let note = group.note.map(|note| note.0);
            let title = group.title.into_iter();
            let rows = group
                .rows
                .into_iter()
                .map(|row| format!("{}={}", row.label, row.value));
            title.chain(rows).chain(missing).chain(note)
        })
        .collect()
}

#[test]
fn a_missing_value_has_no_row_and_is_named_once() {
    let groups = groups(&section(SectionId::Windows));
    assert!(groups[0].rows.iter().all(|row| row.label != "Secure Boot"));
    assert_eq!(
        groups[0].missing_line(false).as_deref(),
        Some("Not reported: Secure Boot.")
    );
}

#[test]
fn devices_get_headings_only_when_there_are_several() {
    let graphics = groups(&section(SectionId::Graphics));
    let titles: Vec<_> = graphics.iter().map(|group| group.title.clone()).collect();
    assert_eq!(titles, [Some("Adapter 1".into()), Some("Adapter 2".into())]);
    assert_eq!(groups(&section(SectionId::Cameras))[0].title, None);
}

#[test]
fn memory_lists_the_totals_then_each_slot() {
    let lines = text(&section(SectionId::Memory));
    assert_eq!(lines[0], "Total=16 GB");
    assert_eq!(
        &lines[2..5],
        ["Slots used=2 of 2", "Empty slots=0", "Slot 1"]
    );
    assert!(lines.contains(&"Part number=EX-8G-3200".to_owned()));
}

#[test]
fn a_disk_behind_a_vendor_driver_has_no_rows_that_say_so() {
    let storage = Section::Storage(StorageInfo {
        disks: vec![vendor_disk(), vendor_disk()],
    });
    assert!(vendor_disk_blocked(&storage));
    let lines = text(&storage);
    for absent in ["Health", "Wear", "Temperature", "Microsoft"] {
        assert!(lines.iter().all(|line| !line.contains(absent)), "{lines:?}");
    }
    assert!(!vendor_disk_blocked(&section(SectionId::Storage)));
}

#[test]
fn a_volume_has_its_space_and_the_used_share() {
    let groups = groups(&section(SectionId::Storage));
    let row = groups[0]
        .rows
        .iter()
        .find(|row| row.label == "C: (Windows)")
        .expect("listed");
    assert_eq!(row.value, "NTFS, 256 GB free of 1023 GB");
    assert!(row.used.is_some_and(|used| used > 0.7 && used < 0.8));
}

#[test]
fn connected_adapters_come_first() {
    let Section::Network(mut info) = section(SectionId::Network) else {
        panic!("network")
    };
    info.adapters.reverse();
    let lines = text(&Section::Network(info));
    assert_eq!(
        &lines[..2],
        ["Adapter 1", "Description=Example Wireless adapter"]
    );
}

#[test]
fn battery_is_hidden_without_a_battery() {
    let Section::Battery(mut info) = section(SectionId::Battery) else {
        panic!("battery")
    };
    assert!(!is_hidden(&section(SectionId::Battery)));
    info.batteries.clear();
    assert!(is_hidden(&Section::Battery(info)));
}

#[test]
fn cooling_without_a_reading_is_one_sentence() {
    let asleep = Fan {
        kind: FanKind::Gpu,
        speed: Err(Unavailable::Asleep),
    };
    for fans in [Vec::new(), vec![asleep]] {
        let lines = text(&Section::Cooling(CoolingInfo { fans }));
        assert_eq!(lines, [NO_FAN_READING]);
    }
    assert_eq!(text(&section(SectionId::Cooling)), ["CPU fan=2900 rpm"]);
}

#[test]
fn no_problem_devices_says_so_without_the_button() {
    let none = Section::ProblemDevices(ProblemDevicesInfo {
        devices: Vec::new(),
    });
    assert_eq!(text(&none), [NO_PROBLEMS]);
    assert!(!offers_device_manager(&none));
    assert!(offers_device_manager(&section(SectionId::ProblemDevices)));
}
