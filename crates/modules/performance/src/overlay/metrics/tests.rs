use tt_core::perf::fps::{FpsAccess, FpsReading};
use tt_core::perf::{
    AsusFans, BatterySample, CpuTemperature, DeviceData, DeviceId, DeviceSample, NetworkSample,
    ThermalZone, Unavailable,
};

use super::*;
use crate::overlay::fake::{cpu, cpu_of, gpu, gpu_of, memory, sample};

fn text(metric: Metric, devices: Vec<DeviceSample>) -> String {
    match read(metric, &sample(devices)) {
        State::Value(value) => format!("{} {}", value.label, value.text),
        State::Missing(label) => format!("{label} n/a"),
        State::Unavailable(reason) => format!("Not available: {reason}"),
    }
}

fn adapter(down: f64, up: f64) -> DeviceSample {
    DeviceSample {
        id: DeviceId::Network(1),
        name: String::new(),
        data: DeviceData::Network(NetworkSample {
            adapter: String::new(),
            link_bits_per_s: Err(Unavailable::NotReported),
            receive_bits_per_s: Ok(down),
            send_bits_per_s: Ok(up),
        }),
    }
}

#[test]
fn texts_are_those_of_the_spec() {
    assert_eq!(text(Metric::Cpu, vec![cpu(cpu_of(34.2))]), "CPU 34%");
    assert_eq!(
        text(Metric::Ram, vec![memory((92 << 30) / 10)]),
        "RAM 9.2 GB"
    );
    assert_eq!(
        text(Metric::Net, vec![adapter(10e6, 1e6), adapter(2e6, 0.0)]),
        "Net ↓ 12 Mbps ↑ 1 Mbps"
    );
    assert_eq!(
        text(Metric::Vram, vec![gpu(1, gpu_of(5.0, 40.0))]),
        "VRAM 1 GB"
    );
}

#[test]
fn a_zone_is_the_hottest_and_an_asus_sensor_is_the_cpu() {
    let mut zones = cpu_of(1.0);
    zones.temperature = Ok(CpuTemperature::ThermalZones(
        [41.0, 58.0]
            .map(|celsius| ThermalZone {
                name: String::new(),
                celsius,
            })
            .to_vec(),
    ));
    assert_eq!(text(Metric::CpuTemp, vec![cpu(zones)]), "Zone 58°C");
    let mut asus = cpu_of(1.0);
    asus.fans = Some(AsusFans {
        cpu_rpm: Ok(2100),
        gpu_rpm: Ok(2400),
    });
    assert_eq!(
        text(Metric::CpuTemp, vec![cpu(asus.clone())]),
        "CPU temp 58°C"
    );
    assert_eq!(text(Metric::Fan, vec![cpu(asus)]), "Fan 2400 rpm");
}

#[test]
fn gpu_is_the_busiest_adapter() {
    let devices = vec![gpu(1, gpu_of(3.0, 40.0)), gpu(2, gpu_of(61.0, 67.0))];
    assert_eq!(text(Metric::Gpu, devices.clone()), "GPU 61%");
    assert_eq!(text(Metric::GpuTemp, devices), "GPU temp 67°C");
}

#[test]
fn missing_for_now_is_not_the_same_as_never() {
    let mut asleep = gpu_of(0.0, 0.0);
    asleep.utilization = Err(Unavailable::Asleep);
    asleep.temperature = Err(Unavailable::Asleep);
    asleep.fan_percent = Err(Unavailable::Asleep);
    let asleep = vec![gpu(1, asleep)];
    assert_eq!(text(Metric::Gpu, asleep.clone()), "GPU n/a");
    assert_eq!(text(Metric::GpuTemp, asleep.clone()), "GPU temp n/a");
    assert_eq!(text(Metric::Fan, asleep), "Fan n/a");

    let mut mute = gpu_of(1.0, 0.0);
    mute.temperature = Err(Unavailable::NoGpuTemperature);
    let mute = vec![gpu(1, mute)];
    assert!(text(Metric::GpuTemp, mute.clone()).starts_with("Not available"));
    assert!(text(Metric::GpuPower, mute.clone()).starts_with("Not available"));
    assert!(text(Metric::Fan, mute).starts_with("Not available"));
}

#[test]
fn what_this_pc_does_not_have_is_unavailable() {
    for metric in [Metric::Gpu, Metric::GpuTemp, Metric::Net, Metric::Battery] {
        assert!(
            matches!(read(metric, &sample(Vec::new())), State::Unavailable(_)),
            "{metric:?}"
        );
    }
    let mut bare = cpu_of(1.0);
    bare.temperature = Err(Unavailable::NotReported);
    bare.power_watts = Err(Unavailable::NoPowerMeter);
    let devices = vec![cpu(bare)];
    for metric in [Metric::CpuTemp, Metric::CpuPower] {
        assert!(matches!(
            read(metric, &sample(devices.clone())),
            State::Unavailable(_)
        ));
    }
    let battery = DeviceSample {
        id: DeviceId::Battery,
        name: String::new(),
        data: DeviceData::Battery(BatterySample {
            charge_percent: Ok(76.0),
            state: Err(Unavailable::NotReported),
            rate_watts: Err(Unavailable::NotReported),
            design_mwh: Err(Unavailable::NotReported),
            full_mwh: Err(Unavailable::NotReported),
            cycles: Err(Unavailable::NotReported),
        }),
    };
    assert_eq!(text(Metric::Battery, vec![battery]), "Bat 76%");
}

#[test]
fn chosen_metrics_follow_the_order_and_skip_unknown_ids() {
    let mut settings = Overlay {
        metrics: ["ram", "fps", "later", "cpu"].map(str::to_owned).to_vec(),
        ..Overlay::default()
    };
    assert_eq!(chosen(&settings), [Metric::Fps, Metric::Cpu, Metric::Ram]);
    settings.order = ["ram", "later", "cpu", "ram"].map(str::to_owned).to_vec();
    assert_eq!(chosen(&settings), [Metric::Ram, Metric::Cpu, Metric::Fps]);
    assert_eq!(ordered(&settings).len(), Metric::ALL.len());
}

#[test]
fn a_sleeping_adapter_is_not_shown_while_another_is_awake() {
    let mut asleep = gpu_of(0.0, 0.0);
    asleep.utilization = Err(Unavailable::Asleep);
    asleep.temperature = Err(Unavailable::Asleep);
    // awake, but with no load counter
    let mut awake = gpu_of(0.0, 51.0);
    awake.utilization = Err(Unavailable::NotReported);
    let devices = vec![gpu(1, asleep), gpu(2, awake)];
    assert_eq!(text(Metric::GpuTemp, devices), "GPU temp 51°C");
}

#[test]
fn fps_values_have_their_texts_and_are_never_zero_when_missing() {
    let reading = FpsReading {
        fps: Some(143.6),
        frame_ms: Some(6.94),
        max_frame_ms: Some(12.0),
        low1: None,
    };
    let texts = [Metric::Fps, Metric::FrameTime, Metric::Low1].map(|metric| {
        match read_fps(metric, reading) {
            State::Value(value) => format!("{} {}", value.label, value.text),
            State::Missing(label) => format!("{label} n/a"),
            State::Unavailable(reason) => format!("Not available: {reason}"),
        }
    });
    assert_eq!(texts, ["FPS 144", "Frame 6.9 ms", "1% low n/a"]);
}

#[test]
fn fps_is_left_out_only_when_it_is_known_that_nothing_can_be_captured() {
    let of = |state, usable| Access {
        state,
        usable,
        unread: false,
    };
    assert_eq!(fps_unavailable(of(None, false)), None);
    for state in [
        FpsAccess::Active,
        FpsAccess::Refused,
        FpsAccess::Removing,
        FpsAccess::RemovedUntilSignOut,
    ] {
        assert_eq!(fps_unavailable(of(Some(state), true)), None, "{state:?}");
    }
    for state in [
        FpsAccess::Off,
        FpsAccess::Unsupported,
        FpsAccess::SignOutNeeded,
        FpsAccess::Blocked,
    ] {
        assert!(
            fps_unavailable(of(Some(state), false)).is_some(),
            "{state:?}"
        );
    }
}

#[test]
fn a_temperature_that_is_switched_off_says_so() {
    let mut off = cpu_of(1.0);
    off.temperature = Err(Unavailable::ThermalZonesOff);
    off.fans = None;
    assert_eq!(
        read(Metric::CpuTemp, &sample(vec![cpu(off)])),
        State::Unavailable("firmware thermal zones are turned off")
    );
}

#[test]
fn overflow_takes_the_next_unit_or_a_bound() {
    assert_eq!(format_fps(12_000.0), ">9999");
    assert_eq!(format_frame_ms(1500.0), ">999.9 ms");
    assert_eq!(bit_rate(12e9), "12 Gbps");
    assert_eq!(format_rpm(12_000), ">9999 rpm");
}
