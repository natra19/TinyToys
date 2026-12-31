use super::parse::{BUS_NVME, descriptor, disk_size, health_log, health_query, seek_penalty};
use super::*;
use tt_core::perf::system::DiskHealth;

const SERIAL: &str = "SENTINEL-SERIAL-0123";

/// A STORAGE_DEVICE_DESCRIPTOR with a product id and a serial number.
fn reply(product: u32, bus: u32) -> Vec<u8> {
    let mut bytes = vec![0u8; 40];
    bytes[16..20].copy_from_slice(&product.to_le_bytes());
    bytes[24..28].copy_from_slice(&60u32.to_le_bytes());
    bytes[28..32].copy_from_slice(&bus.to_le_bytes());
    bytes.extend_from_slice(b"  Model X \0");
    bytes.resize(60, 0);
    bytes.extend_from_slice(SERIAL.as_bytes());
    bytes.push(0);
    bytes
}

#[test]
fn descriptor_reads_model_and_bus_but_never_the_serial() {
    let parsed = descriptor(&reply(40, 17));
    let text = format!("{parsed:?}");
    assert!(!text.contains("SENTINEL"), "{text}");
    let parsed = parsed.expect("parses");
    assert_eq!(parsed.model.as_deref(), Some("Model X"));
    assert_eq!(parsed.bus, BUS_NVME);
}

#[test]
fn hostile_descriptors_give_no_model() {
    assert_eq!(descriptor(&[0u8; 20]), None);
    for offset in [0, 4, 10_000, u32::MAX] {
        assert_eq!(descriptor(&reply(offset, 7)).expect("parses").model, None);
    }
    let mut unterminated = reply(40, 7);
    unterminated.truncate(45);
    assert_eq!(descriptor(&unterminated).expect("parses").model, None);
}

#[test]
fn size_and_seek_penalty_need_the_whole_field() {
    let mut geometry = [0u8; 32];
    assert_eq!(disk_size(&geometry), None);
    geometry[24] = 1;
    assert_eq!(disk_size(&geometry), Some(1));
    assert_eq!(disk_size(&geometry[..31]), None);
    assert_eq!(seek_penalty(&[0; 8]), None);
    assert_eq!(seek_penalty(&[0; 9]), Some(DiskKind::Ssd));
}

fn health_reply(warning: u8, used: u8) -> Vec<u8> {
    let mut reply = health_query().to_vec();
    let log = 8 + 40;
    reply[log] = warning;
    reply[log + 1] = 0x30;
    reply[log + 2] = 0x01;
    reply[log + 5] = used;
    reply
}

#[test]
fn health_log_maps_warnings() {
    let read = |w| health_log(&health_reply(w, 7)).expect("parses");
    assert_eq!(read(0).health, DiskHealth::Healthy);
    assert_eq!(read(0).percent_used, 7);
    assert_eq!(read(1).health, DiskHealth::Warning);
    assert_eq!(read(4).health, DiskHealth::Unhealthy);
}

#[test]
fn truncated_or_empty_health_logs_are_rejected() {
    assert_eq!(health_log(&health_reply(0, 0)[..50]), None);
    assert_eq!(health_log(&health_query()), None);
    assert_eq!(health_log(&[]), None);
    let mut hostile = health_reply(0, 0);
    hostile[24..28].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(health_log(&hostile), None);
}

#[test]
fn reading_this_pc_gives_a_well_formed_section() {
    let info = read(false).expect("reads");
    assert!(info.disks.iter().all(|d| d.size != Ok(0)));
}

#[test]
fn the_geometry_buffer_ends_before_the_partition_ids() {
    use windows::Win32::System::Ioctl::DISK_GEOMETRY_EX;
    assert_eq!(GEOMETRY_LEN, std::mem::offset_of!(DISK_GEOMETRY_EX, Data));
    let mut reply = [0u8; GEOMETRY_LEN];
    reply[24] = 1;
    assert_eq!(disk_size(&reply), Some(1));
}

#[test]
fn a_disk_that_may_not_be_asked_is_not_sent_the_health_query() {
    use tt_core::perf::Unavailable;
    let refused = Err(Unavailable::DiskDriver);
    assert_eq!(super::health_wanted(Ok(()), true, BUS_NVME), Ok(()));
    assert_eq!(super::health_wanted(refused, true, BUS_NVME), refused);
}
