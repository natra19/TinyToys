//! Pictures of the System info tab, as `system-*.png`.

use tt_core::perf::system::*;
use tt_core::settings::PerformanceTab;

use super::Screen;
use crate::engine::Event;
use crate::system::samples::{gpu, section, vendor_disk, wifi};
use crate::window::fake::Call;

fn generation(screen: &Screen) -> u64 {
    let calls = screen.rig.calls();
    let asked = calls.iter().rev().find_map(|call| match call {
        Call::LoadSections(generation, _) => Some(*generation),
        _ => None,
    });
    asked.expect("asked")
}

fn answer(screen: &Screen, data: Section) {
    let generation = generation(screen);
    screen.event(Event::Section(generation, data.id(), Ok(data)));
}

fn fill(screen: &Screen) {
    for id in SectionId::ALL {
        answer(screen, section(id));
    }
}

/// What a real laptop answers: long names, two GPUs, a disk behind a vendor's driver.
fn real(screen: &Screen) {
    let Section::Processor(mut processor) = section(SectionId::Processor) else {
        panic!("processor")
    };
    processor.name = Ok("AMD Ryzen 7 6800H with Radeon Graphics".into());
    answer(screen, Section::Processor(processor));
    let mut nvidia = gpu("NVIDIA GeForce RTX 3060 Laptop GPU", 6 << 30);
    nvidia.displays = Vec::new();
    let mut radeon = gpu("AMD Radeon(TM) Graphics", 512 << 20);
    radeon.displays = vec!["EXM2400".into(), "Built-in display".into()];
    answer(
        screen,
        Section::Graphics(GraphicsInfo {
            adapters: vec![radeon, nvidia],
        }),
    );
    let mut disk = vendor_disk();
    disk.model = Ok("Example Micron 2450 NVMe 1024GB Solid State Drive".into());
    answer(screen, Section::Storage(StorageInfo { disks: vec![disk] }));
    let mut adapter = wifi();
    adapter.description = "Intel(R) Wi-Fi 6E AX211 160MHz Wireless Network Adapter".into();
    adapter.mac = Ok("00-00-5E-00-53-01".into());
    adapter.ipv4 = vec!["192.0.2.10".into()];
    adapter.ipv6 = vec![
        "2001:db8:85a3:8d3:1319:8a2e:370:7348".into(),
        "2001:db8::8a2e:370:7334".into(),
    ];
    adapter.gateways = vec!["192.0.2.1".into()];
    adapter.dns = vec!["192.0.2.1".into(), "198.51.100.1".into()];
    answer(
        screen,
        Section::Network(NetworkInfo {
            adapters: vec![adapter],
        }),
    );
}

fn page(screen: &Screen, id: &str) {
    screen.click(&format!("sys-nav-{id}"));
    screen.both(&format!("system-{id}"));
}

fn system_states(theme: &'static str) {
    let screen = Screen::new(theme, PerformanceTab::System);
    screen.both("system-overview-loading");
    fill(&screen);
    real(&screen);
    screen.both("system-overview");
    screen.draw("system-overview-150", 960, 640, 1.5);
    screen.draw("system-overview", 960, 640, 1.0);
    for id in [
        "windows",
        "processor",
        "motherboard",
        "memory",
        "graphics",
        "displays",
    ] {
        page(&screen, id);
    }
    for id in ["storage", "network", "battery", "problem-devices"] {
        page(&screen, id);
    }
    screen.click("sys-nav-storage");
    screen.draw("system-storage-150", 960, 640, 1.5);
    screen.draw("system-storage", 960, 640, 1.0);
    screen.click("sys-turn-on");
    screen.both("system-storage-question");
    screen.key(&[], slint::platform::Key::Escape);
    let failed = Err(SystemError::Malformed);
    let generation = generation(&screen);
    screen.event(Event::Section(generation, SectionId::Storage, failed));
    screen.both("system-failed");
    // the ring of the keyboard on the list
    screen.click("sys-nav-memory");
    screen.key(&[], slint::platform::Key::DownArrow);
    screen.both("system-keyboard");
}

macro_rules! renders {
    ($($test:ident => $theme:literal;)*) => {
        $(#[test]
        fn $test() {
            system_states($theme);
        })*
    };
}

renders! {
    system_light => "light";
    system_dark => "dark";
    system_contrast => "contrast";
}
