use super::*;

fn open(tab: PerformanceTab) -> ViewState {
    ViewState {
        window: WindowState::Open,
        paused: false,
        tab,
        selected: DeviceId::Memory,
        firmware_zones: false,
        vendor_disks: false,
    }
}

#[test]
fn closed_minimized_and_paused_demand_nothing() {
    let tabs = [
        PerformanceTab::Processes,
        PerformanceTab::Performance,
        PerformanceTab::Connections,
    ];
    for tab in tabs {
        for window in [WindowState::Closed, WindowState::Minimized] {
            let view = ViewState {
                window,
                ..open(tab)
            };
            assert!(demand_for(view).is_nothing());
        }
        let paused = ViewState {
            paused: true,
            ..open(tab)
        };
        assert!(demand_for(paused).is_nothing());
    }
}

#[test]
fn each_tab_demands_only_its_sources() {
    let processes = demand_for(open(PerformanceTab::Processes));
    assert!(processes.processes && !processes.device_summaries);
    assert_eq!(processes.device_details, None);
    let connections = demand_for(open(PerformanceTab::Connections));
    assert!(connections.connections && !connections.processes);
    assert!(!processes.connections);
    let devices = demand_for(open(PerformanceTab::Performance));
    assert!(!devices.processes && devices.device_summaries);
    assert_eq!(devices.device_details, Some(DeviceId::Memory));
}

#[test]
fn intervals_are_one_two_and_five_seconds() {
    assert_eq!(interval(UpdateSeconds::One), Duration::from_secs(1));
    assert_eq!(interval(UpdateSeconds::Two), Duration::from_secs(2));
    assert_eq!(interval(UpdateSeconds::Five), Duration::from_secs(5));
}

#[test]
fn a_newer_snapshot_replaces_the_pending_one() {
    let mailbox = Mailbox::default();
    assert!(mailbox.put(1));
    assert!(!mailbox.put(2));
    assert_eq!(mailbox.take(), Some(2));
    assert_eq!(mailbox.take(), None);
    assert!(mailbox.put(3));
}

#[test]
fn the_system_tab_samples_nothing() {
    let view = ViewState {
        window: WindowState::Open,
        tab: PerformanceTab::System,
        ..ViewState::default()
    };
    assert!(demand_for(view).is_nothing());
}

#[test]
fn thermal_zones_are_allowed_only_by_the_setting_on_the_processor_page() {
    let mut view = open(PerformanceTab::Performance);
    view.firmware_zones = true;
    assert!(!demand_for(view).firmware_zones);
    view.selected = DeviceId::Cpu;
    assert!(demand_for(view).firmware_zones);
    view.firmware_zones = false;
    assert!(!demand_for(view).firmware_zones);
}

#[test]
fn vendor_disks_are_allowed_only_by_the_setting_on_a_disk_page() {
    let mut view = open(PerformanceTab::Performance);
    view.vendor_disks = true;
    assert!(!demand_for(view).vendor_disks);
    view.selected = DeviceId::Disk(0);
    assert!(demand_for(view).vendor_disks);
    view.vendor_disks = false;
    assert!(!demand_for(view).vendor_disks);
}

#[test]
fn the_connections_tab_demands_the_tables_and_nothing_else() {
    let demand = demand_for(open(PerformanceTab::Connections));
    assert_eq!(
        demand,
        Demand {
            connections: true,
            ..Demand::default()
        }
    );
}
