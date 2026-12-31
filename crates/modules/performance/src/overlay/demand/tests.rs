use tt_core::perf::DeviceId;

use super::*;

#[test]
fn only_the_sources_of_the_chosen_metrics_are_asked_for() {
    assert!(demand_for(&[], false).is_nothing());
    let demand = demand_for(&[Metric::Cpu, Metric::Ram], false);
    assert!(!demand.processes && !demand.device_summaries);
    assert_eq!(demand.device_details, None);
    assert!(demand.wants(DeviceId::Cpu) && demand.wants(DeviceId::Memory));
    for id in [
        DeviceId::Gpu(1),
        DeviceId::Network(1),
        DeviceId::Disk(0),
        DeviceId::Battery,
    ] {
        assert!(!demand.wants(id), "{id:?}");
    }
    assert!(!demand.parts.cpu_heat && !demand.parts.gpu_sensors);
}

#[test]
fn a_driver_is_asked_only_for_what_only_it_knows() {
    assert!(
        !demand_for(&[Metric::Gpu, Metric::Vram], false)
            .parts
            .gpu_sensors
    );
    for metric in [Metric::GpuTemp, Metric::GpuPower, Metric::Fan] {
        assert!(demand_for(&[metric], false).parts.gpu_sensors, "{metric:?}");
    }
}

#[test]
fn thermal_zones_are_allowed_only_by_the_setting_and_for_the_temperature() {
    assert!(demand_for(&[Metric::CpuTemp], true).firmware_zones);
    assert!(!demand_for(&[Metric::CpuTemp], false).firmware_zones);
    // fans need the processor's heat on an ASUS PC, never the firmware's zones
    assert!(!demand_for(&[Metric::Fan], true).firmware_zones);
}
