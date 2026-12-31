use super::*;

#[test]
fn instances_give_the_number_and_letters() {
    let found = disk("1 D: E:");
    assert_eq!(found.map(|d| (d.0, d.1)), Some((1, "D: E:".to_owned())));
    assert_eq!(disk("2").map(|d| d.0), Some(2));
    assert_eq!(disk("_Total"), None);
}

#[test]
fn only_the_product_id_is_taken_from_the_descriptor() {
    let mut reply = vec![0u8; 64];
    reply[16] = 40;
    reply[40..48].copy_from_slice(b"Model 1 ");
    assert_eq!(product(&reply), Some("Model 1".to_owned()));
    reply[16] = 200;
    assert_eq!(product(&reply), None);
    assert_eq!(product(&reply[..10]), None);
}

#[test]
fn a_temperature_needs_a_sensor_and_a_plausible_value() {
    let mut reply = [0u8; 40];
    assert_eq!(celsius(&reply), Err(Unavailable::NoDiskTemperature));
    reply[12] = 1;
    reply[26] = 43;
    assert_eq!(celsius(&reply), Ok(43.0));
    reply[27] = 0x80;
    assert_eq!(celsius(&reply), Err(Unavailable::NoDiskTemperature));
}

#[test]
fn a_disk_of_an_untrusted_driver_is_not_opened_for_its_temperature() {
    // no such disk: opening it would read as `Failed`
    let refused = Err(Unavailable::DiskDriver);
    assert_eq!(temperature(9_999, refused), Err(Unavailable::DiskDriver));
}

#[test]
fn a_disk_part_opens_no_disk() {
    let part = Demand {
        parts: tt_core::perf::Parts {
            disk: true,
            ..Default::default()
        },
        // even with both permissions
        vendor_disks: true,
        ..Demand::default()
    };
    assert!(!asks_model(&part, 0));
    let listed = Demand {
        device_summaries: true,
        ..part
    };
    assert!(asks_model(&listed, 0));

    let mut found = Vec::new();
    let mut disks = Disks::default();
    disks.sample(&part, &mut found);
    assert!(disks.models.is_empty() && disks.drivers.is_empty());
    assert!(found.iter().all(|device| matches!(
        &device.data,
        DeviceData::Disk(d) if d.model == Err(Unavailable::NotReported)
            && d.temperature == Err(Unavailable::NotReported)
    )));
    if found.is_empty() {
        eprintln!("SKIPPED (partly not verified): no physical disk counters");
    }
}
