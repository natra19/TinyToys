use super::*;

const LISTED: [DeviceId; 3] = [DeviceId::Cpu, DeviceId::Memory, DeviceId::Disk(0)];

#[test]
fn a_vanished_selection_becomes_the_processor() {
    assert_eq!(reconcile(DeviceId::Disk(0), &LISTED), DeviceId::Disk(0));
    assert_eq!(reconcile(DeviceId::Disk(1), &LISTED), DeviceId::Cpu);
}

#[test]
fn up_and_down_stop_at_the_ends() {
    assert_eq!(neighbour(DeviceId::Cpu, &LISTED, -1), DeviceId::Cpu);
    assert_eq!(neighbour(DeviceId::Cpu, &LISTED, 1), DeviceId::Memory);
    assert_eq!(neighbour(DeviceId::Disk(0), &LISTED, 1), DeviceId::Disk(0));
    assert_eq!(neighbour(DeviceId::Battery, &[], 1), DeviceId::Cpu);
}
