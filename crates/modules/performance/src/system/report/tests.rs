//! AC-S2. A new field of a section struct does not compile until `view.rs` says whether it is
//! copied, because every struct is destructured there without `..`.

use tt_core::perf::system::*;

use super::*;
use crate::system::samples::{SENTINEL, loaded, section as sample, vendor_disk};

#[test]
fn every_shown_section_has_a_heading_and_field_lines() {
    let text = all(&loaded());
    for id in SectionId::ALL {
        assert!(text.contains(&format!("## {}\n- ", id.title())), "{text}");
    }
    let lines = text.lines().filter(|line| !line.is_empty());
    for line in lines {
        assert!(line.starts_with("## ") || line.starts_with("- "), "{line}");
    }
}

#[test]
fn excluded_fields_are_never_copied() {
    let state = loaded();
    for text in [all(&state), overview(&state)] {
        assert!(!text.contains(SENTINEL), "{text}");
        for excluded in ["earbuds", "headphones", "Paired", "Output", "Input"] {
            assert!(!text.contains(excluded), "{excluded} in {text}");
        }
    }
}

#[test]
fn network_audio_and_bluetooth_leave_out_addresses_and_names() {
    let state = loaded();
    let network = section(&state, SectionId::Network).expect("shown");
    assert!(
        network.contains("- Adapter 1 Link speed: 866 Mbps"),
        "{network}"
    );
    for excluded in ["MAC", "IPv", "Gateway", "DNS"] {
        assert!(!network.contains(excluded), "{network}");
    }
    assert_eq!(
        section(&state, SectionId::Audio).expect("shown"),
        "## Audio\n- Adapter driver: Example Audio 6.0"
    );
    assert_eq!(
        section(&state, SectionId::Bluetooth).expect("shown"),
        "## Bluetooth\n- Adapter: Example Bluetooth adapter"
    );
}

#[test]
fn missing_values_are_named_as_on_the_page() {
    let text = section(&loaded(), SectionId::Memory).expect("shown");
    assert!(text.contains("- Slot 2 Not reported: Maker."), "{text}");
}

#[test]
fn the_overview_copies_its_tiles() {
    let text = overview(&loaded());
    assert!(
        text.starts_with("## Overview\n- PC: Example Book 15\n- Windows: "),
        "{text}"
    );
    assert!(
        text.contains("- Memory: 16 GB DDR4; 2 slots, 3200 MT/s"),
        "{text}"
    );
}

#[test]
fn a_disk_that_was_not_asked_is_said_once() {
    let state = with(Section::Storage(StorageInfo {
        disks: vec![vendor_disk(), vendor_disk()],
    }));
    let text = section(&state, SectionId::Storage).expect("shown");
    assert_eq!(text.matches("not from Microsoft").count(), 1, "{text}");
}

#[test]
fn a_value_cannot_break_the_format() {
    let state = with(Section::Cameras(CamerasInfo {
        cameras: vec![Camera {
            name: "Cam\r\n## Fake\u{2028}- [x](y) *a* <b> snd_hda".into(),
            driver: Ok("`1`".into()),
        }],
    }));
    assert_eq!(
        section(&state, SectionId::Cameras).expect("shown"),
        "## Cameras\n- Name: Cam ## Fake - \\[x\\](y) \\*a\\* \\<b\\> snd_hda\n\
         - Driver: \\`1\\`"
    );
}

#[test]
fn hidden_sections_are_left_out() {
    let state = with(Section::Battery(BatteryInfo {
        batteries: Vec::new(),
        charge_percent: Ok(0.0),
        power: Ok(BatteryPower::OnBattery),
    }));
    assert_eq!(section(&state, SectionId::Battery), None);
    assert!(!all(&state).contains("## Battery"));
}

#[test]
fn an_unread_section_is_not_available() {
    let state = SystemState::default();
    assert_eq!(
        section(&state, SectionId::Windows).expect("shown"),
        "## Windows\n- Not available"
    );
}

fn with(replaced: Section) -> SystemState {
    let mut state = SystemState::default();
    let request = state.refresh();
    for id in request.sections {
        let answer = if id == replaced.id() {
            replaced.clone()
        } else {
            sample(id)
        };
        state.receive(request.generation, id, Ok(answer));
    }
    state
}

#[test]
fn entities_and_reordering_characters_are_neutralised() {
    assert_eq!(plain("A &amp; B\u{202e}cod"), r"A \&amp; Bcod");
}
