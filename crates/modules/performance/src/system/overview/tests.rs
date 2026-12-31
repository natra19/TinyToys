use tt_core::perf::Unavailable;

use super::*;
use crate::system::samples::{gpu, loaded, section, wifi};

fn facts(state: &SystemState, id: SectionId) -> (Vec<String>, Vec<String>) {
    let tile = overview(state).tiles.into_iter().find(|tile| tile.id == id);
    match tile.expect("a tile").content {
        TileContent::Facts { lines, details, .. } => (lines, details),
        TileContent::State(state) => panic!("{state}"),
    }
}

fn with(answer: Section) -> SystemState {
    let mut state = loaded();
    let request = state.refresh();
    state.receive(request.generation, answer.id(), Ok(answer));
    state
}

#[test]
fn the_heading_names_the_pc_and_windows() {
    let overview = overview(&loaded());
    assert_eq!(overview.title, "Example Book 15");
    assert_eq!(overview.subtitle, "Windows 11 Pro, version 24H2");
}

#[test]
fn each_area_says_the_line_people_look_for() {
    let state = loaded();
    assert_eq!(
        facts(&state, SectionId::Processor),
        (
            vec!["Example Core 6-core processor".to_owned()],
            vec!["6 cores, 12 threads".to_owned()]
        )
    );
    assert_eq!(
        facts(&state, SectionId::Memory),
        (
            vec!["16 GB DDR4".to_owned()],
            vec!["2 slots, 3200 MT/s".to_owned()]
        )
    );
    assert_eq!(
        facts(&state, SectionId::Graphics).0,
        ["Example GPU · 6 GB", "Example iGPU · 512 MB"]
    );
    let storage = facts(&state, SectionId::Storage);
    assert_eq!(storage.0.len(), 2);
    assert_eq!(storage.1, ["C: 256 GB free of 1023 GB"]);
    assert_eq!(
        facts(&state, SectionId::Network),
        (
            vec!["Example Wireless adapter".to_owned()],
            vec!["Wi-Fi, 866 Mbps".to_owned()]
        )
    );
    assert_eq!(
        facts(&state, SectionId::Battery),
        (
            vec!["82 %, charging".to_owned()],
            vec!["Health 76 %, 58.0 Wh when full".to_owned()]
        )
    );
}

#[test]
fn many_devices_are_counted_not_listed() {
    let adapters = (0..5).map(|n| gpu(&format!("GPU {n}"), 1 << 30)).collect();
    let state = with(Section::Graphics(GraphicsInfo { adapters }));
    let lines = facts(&state, SectionId::Graphics).0;
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[2], "and 3 more");
}

#[test]
fn nothing_connected_is_said() {
    let mut adapter = wifi();
    adapter.state = Ok(LinkState::Disconnected);
    let state = with(Section::Network(NetworkInfo {
        adapters: vec![adapter],
    }));
    assert_eq!(facts(&state, SectionId::Network).0, ["Not connected"]);
}

#[test]
fn problem_devices_show_only_when_there_are_some_and_no_battery_no_tile() {
    let ids = |state: &SystemState| -> Vec<SectionId> {
        overview(state).tiles.iter().map(|tile| tile.id).collect()
    };
    assert!(ids(&loaded()).contains(&SectionId::ProblemDevices));
    let none = with(Section::ProblemDevices(ProblemDevicesInfo {
        devices: Vec::new(),
    }));
    assert!(!ids(&none).contains(&SectionId::ProblemDevices));
    let Section::Battery(mut info) = section(SectionId::Battery) else {
        panic!("battery")
    };
    info.batteries.clear();
    let desktop = with(Section::Battery(info));
    assert!(!ids(&desktop).contains(&SectionId::Battery));
}

#[test]
fn missing_parts_are_left_out_and_loading_is_said_per_tile() {
    let mut state = SystemState::default();
    state.refresh();
    let overview_now = overview(&state);
    assert_eq!(overview_now.title, "This PC");
    assert_eq!(overview_now.subtitle, LOADING);
    assert!(
        overview_now
            .tiles
            .iter()
            .all(|tile| tile.content == TileContent::State(LOADING))
    );
    assert_eq!(overview_now.tiles.len(), 7, "no warning tile while loading");

    let Section::Processor(mut info) = section(SectionId::Processor) else {
        panic!("processor")
    };
    info.name = Err(Unavailable::NotReported);
    info.cores = Err(Unavailable::Failed);
    let state = with(Section::Processor(info));
    assert_eq!(
        facts(&state, SectionId::Processor),
        (Vec::new(), vec!["12 threads".to_owned()])
    );
}

#[test]
fn only_storage_and_battery_have_a_meter() {
    for tile in overview(&loaded()).tiles {
        let TileContent::Facts { used, .. } = tile.content else {
            panic!("{:?}", tile.content);
        };
        let wanted = match tile.id {
            SectionId::Storage => Some(0.75),
            SectionId::Battery => Some(0.82),
            _ => None,
        };
        // whole bytes: the shares are not exact
        let rounded = used.map(|share| (share * 100.0).round() / 100.0);
        assert_eq!(rounded, wanted, "{:?}", tile.id);
    }
}
