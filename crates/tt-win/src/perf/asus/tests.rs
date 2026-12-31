use super::*;

#[test]
fn the_request_is_the_read_method_with_a_fixed_id() {
    let request = Sensor::CpuFan.request();
    assert_eq!(&request[..4], b"DSTS");
    assert_eq!(
        request[4..],
        [8, 0, 0, 0, 0x13, 0x00, 0x11, 0x00, 0, 0, 0, 0]
    );
    assert_eq!(Sensor::GpuFan.id(), 0x0011_0014);
    assert_eq!(Sensor::CpuTemperature.id(), 0x0012_0094);
}

#[test]
fn implausible_and_absent_values_are_rejected() {
    assert_eq!(Sensor::CpuFan.decode(0x0001_001F), Ok(3100));
    assert_eq!(Sensor::GpuFan.decode(0x0001_0000), Ok(0));
    assert_eq!(Sensor::CpuTemperature.decode(0x0001_005E), Ok(94));
    let missing = Err(Unavailable::NotReported);
    assert_eq!(Sensor::CpuFan.decode(0x0000_001F), missing);
    assert_eq!(Sensor::CpuFan.decode(0x0001_0065), missing);
    assert_eq!(Sensor::CpuTemperature.decode(0x0001_0000), missing);
    assert_eq!(Sensor::CpuTemperature.decode(0x0001_007E), missing);
}
