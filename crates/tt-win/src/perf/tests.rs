use super::*;

#[test]
fn details_are_read_in_full_and_the_rest_in_summary() {
    let demand = Demand {
        device_summaries: true,
        device_details: Some(DeviceId::Disk(1)),
        ..Demand::default()
    };
    assert_eq!(wanted(&demand, DeviceId::Disk(1)), Some(Detail::Full));
    assert_eq!(wanted(&demand, DeviceId::Disk(0)), Some(Detail::Summary));
}

#[test]
fn details_alone_demand_only_that_device() {
    let demand = Demand {
        device_details: Some(DeviceId::Gpu(7)),
        ..Demand::default()
    };
    assert_eq!(wanted(&demand, DeviceId::Cpu), None);
    assert!(any_wanted(&demand, |id| matches!(id, DeviceId::Gpu(_))));
    assert!(!any_wanted(&demand, |id| matches!(id, DeviceId::Disk(_))));
}
