//! The real readers of System info that need no desktop. Shapes and plausibility only: no value
//! is printed, so a failure names the section or the field alone.

use tt_core::perf::system::{LinkState, Section, SectionId, SystemSource};
use tt_win::system_info::SystemInfo;

fn load(id: SectionId) -> Section {
    match SystemInfo::default().load_section(id) {
        Ok(section) => section,
        Err(error) => panic!("{}: {error}", id.id()),
    }
}

#[test]
fn every_section_answers_with_its_own_kind() {
    use SectionId::{Displays, Graphics, Memory, Motherboard, Processor, Windows};
    for id in [Windows, Processor, Motherboard, Memory, Graphics] {
        assert!(load(id).id() == id, "{}", id.id());
    }
    // A session without a display, such as a service's, may refuse the query.
    if let Ok(section) = SystemInfo::default().load_section(Displays) {
        assert!(section.id() == Displays);
    }
}

#[test]
fn the_basic_facts_are_read() {
    let Section::Windows(windows) = load(SectionId::Windows) else {
        panic!("windows")
    };
    assert!(windows.build.is_ok() && windows.edition.is_ok());
    let Section::Processor(processor) = load(SectionId::Processor) else {
        panic!("processor")
    };
    let counts = (processor.cores, processor.logical_processors);
    assert!(matches!(counts, (Ok(c), Ok(l)) if c > 0 && l >= c));
    let Section::Memory(memory) = load(SectionId::Memory) else {
        panic!("memory")
    };
    assert!(memory.total.is_ok_and(|bytes| bytes > 0));
}

#[test]
fn what_is_read_is_plausible() {
    let Section::Windows(windows) = load(SectionId::Windows) else {
        panic!("windows")
    };
    assert!(
        windows.installed.is_ok_and(|day| day.len() == 10),
        "installed"
    );
    assert!(windows.uptime_seconds.is_ok_and(|s| s > 0), "uptime");
    assert!(
        windows.device_name.is_ok() && windows.language.is_ok(),
        "names"
    );
    assert!(windows.architecture.is_ok(), "architecture");

    let Section::Processor(processor) = load(SectionId::Processor) else {
        panic!("processor")
    };
    assert!(processor.signature.is_ok(), "signature");
    let caches = processor.caches.expect("caches");
    assert!(caches.l1 > 0 && caches.l1 < 64 << 20, "L1");
    assert!(caches.l2 < 1 << 30 && caches.l3 < 2 << 30, "L2 and L3");
    if let (Some(hybrid), Ok(cores)) = (processor.hybrid, processor.cores) {
        assert!(hybrid.performance + hybrid.efficiency == cores, "hybrid");
    }

    let Section::Motherboard(board) = load(SectionId::Motherboard) else {
        panic!("motherboard")
    };
    assert!(board.bios_mode.is_ok(), "BIOS mode");

    let Section::Memory(memory) = load(SectionId::Memory) else {
        panic!("memory")
    };
    let (Ok(total), Ok(usable)) = (memory.total, memory.usable) else {
        panic!("memory sizes")
    };
    assert!(usable <= total && usable > total / 2, "usable");

    let Section::Storage(storage) = load(SectionId::Storage) else {
        panic!("storage")
    };
    let volumes: Vec<_> = storage.disks.iter().flat_map(|d| &d.volumes).collect();
    assert_eq!(
        volumes.iter().filter(|v| v.system).count(),
        1,
        "system drive"
    );
    for volume in volumes {
        if let (Ok(total), Ok(free)) = (volume.total, volume.free) {
            assert!(free <= total, "space");
        }
    }

    let Section::Network(network) = load(SectionId::Network) else {
        panic!("network")
    };
    for adapter in network.adapters {
        assert!(adapter.mac.is_ok_and(|mac| mac.len() == 17), "MAC");
        let connected = adapter.state == Ok(LinkState::Connected);
        assert!(!connected || !adapter.ipv4.is_empty() || !adapter.ipv6.is_empty());
    }

    let Section::Graphics(graphics) = load(SectionId::Graphics) else {
        panic!("graphics")
    };
    assert!(!graphics.adapters.is_empty(), "adapters");
}
