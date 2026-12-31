use super::*;

#[test]
fn nothing_is_demanded_by_default() {
    assert!(Demand::default().is_nothing());
    let demand = Demand {
        processes: true,
        ..Demand::default()
    };
    assert!(!demand.is_nothing());
}

#[test]
fn merged_demand_reads_enough_for_both() {
    let window = Demand {
        processes: true,
        ..Demand::default()
    };
    let overlay = Demand {
        parts: Parts {
            memory: true,
            gpu_sensors: true,
            ..Parts::default()
        },
        ..Demand::default()
    };
    let both = window.merged(overlay);
    assert!(both.processes && both.parts == overlay.parts);
    assert!(both.wants(DeviceId::Memory) && both.wants(DeviceId::Gpu(3)));
    assert!(!both.wants(DeviceId::Cpu) && !both.wants(DeviceId::Disk(0)));
    assert!(!overlay.is_nothing());
}

#[test]
fn reasons_read_as_the_spec_writes_them() {
    assert_eq!(
        Unavailable::Protected.message(),
        "Not available. Windows protects this process."
    );
    assert_eq!(
        Unavailable::Failed.message(),
        "Not available. Couldn't read it from Windows."
    );
    assert_eq!(
        Unavailable::Asleep.message(),
        "Not available: the GPU is asleep and is not woken to read it."
    );
    assert_eq!(
        Unavailable::NoPowerMeter.reason(),
        "This PC has no power meter for the processor."
    );
    assert_eq!(
        Unavailable::Protected.hint(),
        "Not available: Windows protects this process."
    );
}

#[test]
fn devices_order_as_the_list_shows_them() {
    let mut ids = [
        DeviceId::Battery,
        DeviceId::Gpu(1),
        DeviceId::Network(2),
        DeviceId::Disk(0),
        DeviceId::Memory,
        DeviceId::Cpu,
    ];
    ids.sort();
    assert_eq!(ids[0], DeviceId::Cpu);
    assert_eq!(ids[2], DeviceId::Disk(0));
    assert_eq!(ids[5], DeviceId::Battery);
}

#[test]
fn process_details_do_not_print_the_command_line() {
    let details = ProcessDetails {
        command_line: Ok("app --token secret".to_owned()),
        priority: Ok(Priority::Normal),
        efficiency_mode: Ok(false),
    };
    assert!(!format!("{details:?}").contains("secret"));
}

#[test]
fn debug_output_holds_no_names_or_paths() {
    let record = ProcessRecord {
        name: "SENTINEL.exe".to_owned(),
        ..ProcessRecord::default()
    };
    let facts = ProcessFacts {
        path: Ok(r"C:\SENTINEL\a.exe".into()),
        description: Some("SENTINEL".to_owned()),
        account: Ok(Account::You),
        elevated: Ok(false),
        critical: false,
        access: Ok(()),
    };
    assert!(!format!("{record:?}{facts:?}").contains("SENTINEL"));
}

#[test]
fn device_debug_output_holds_no_names() {
    let unread = Err(Unavailable::NotReported);
    let device = DeviceSample {
        id: DeviceId::Disk(0),
        name: "SENTINEL".to_owned(),
        data: DeviceData::Disk(DiskSample {
            model: Ok("SENTINEL".to_owned()),
            active_percent: Ok(1.0),
            read_bytes_per_s: Err(Unavailable::NotReported),
            write_bytes_per_s: Err(Unavailable::NotReported),
            temperature: unread,
        }),
    };
    let network = NetworkSample {
        adapter: "SENTINEL".to_owned(),
        link_bits_per_s: Err(Unavailable::NotReported),
        receive_bits_per_s: Err(Unavailable::NotReported),
        send_bits_per_s: Err(Unavailable::NotReported),
    };
    let zone = ThermalZone {
        name: "SENTINEL".to_owned(),
        celsius: 40.0,
    };
    let cpu = CpuSample {
        model: Ok("SENTINEL".to_owned()),
        total: unread,
        per_core: Err(Unavailable::NotReported),
        clock_mhz: Err(Unavailable::NotReported),
        power_watts: unread,
        temperature: Ok(CpuTemperature::ThermalZones(vec![zone.clone()])),
        fans: None,
        processes: Err(Unavailable::NotReported),
        threads: Err(Unavailable::NotReported),
        uptime: Err(Unavailable::NotReported),
    };
    assert!(!format!("{device:?}{network:?}{zone:?}{cpu:?}").contains("SENTINEL"));
}

#[test]
fn the_busiest_adapter_is_the_first_with_the_highest_load() {
    let pick = |loads: [Option<u8>; 3]| super::busiest_adapter(loads.into_iter().enumerate());
    assert_eq!(pick([None, Some(0), Some(0)]), Some(1));
    assert_eq!(pick([Some(3), Some(9), None]), Some(1));
    assert_eq!(pick([None, None, None]), None);
}

#[test]
fn a_disk_part_reads_disks_and_nothing_else() {
    let recorder = Demand {
        parts: Parts {
            disk: true,
            ..Parts::default()
        },
        ..Demand::default()
    };
    assert!(recorder.wants(DeviceId::Disk(1)));
    assert!(!recorder.wants(DeviceId::Cpu) && !recorder.wants(DeviceId::Network(0)));
    assert!(Demand::default().merged(recorder).wants(DeviceId::Disk(1)));
}

#[test]
fn a_plain_snapshot_and_connections_each_list_processes() {
    let plain = Demand {
        process_snapshot: true,
        ..Demand::default()
    };
    let connections = Demand {
        connections: true,
        ..Demand::default()
    };
    for demand in [plain, connections] {
        assert!(!demand.is_nothing() && demand.wants_process_list() && !demand.processes);
    }
    let both = plain.merged(connections);
    assert!(both.process_snapshot && both.connections);
    assert!(!Demand::default().wants_process_list());
}

#[test]
fn an_endpoint_does_not_print_its_address() {
    let endpoint = Endpoint {
        protocol: Protocol::Tcp,
        local: "192.0.2.7:4711".parse().expect("address"),
        remote: Some("198.51.100.9:443".parse().expect("address")),
        state: Some(TcpState::Established),
        pid: 12,
    };
    let text = format!("{endpoint:?}");
    assert!(!text.contains("192.0") && !text.contains("198.51") && !text.contains("4711"));
}

#[test]
fn a_file_user_does_not_print_names() {
    let user = FileUser {
        identity: ProcessIdentity::default(),
        name: "Secret App".to_owned(),
        kind: AppKind::Service("SecretSvc".to_owned()),
    };
    assert!(!format!("{user:?}").contains("Secret"));
}
