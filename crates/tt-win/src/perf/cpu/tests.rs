use super::*;

fn items(list: &[(&str, Option<f64>)]) -> Items {
    list.iter().map(|&(n, v)| (n.to_owned(), v)).collect()
}

#[test]
fn processors_are_ordered_by_group_then_number_and_capped() {
    let list = items(&[
        ("1,0", Some(4.0)),
        ("0,10", Some(3.0)),
        ("0,_Total", Some(50.0)),
        ("0,2", Some(126.0)),
        ("_Total", Some(50.0)),
    ]);
    assert_eq!(per_core(&list), Ok(vec![100.0, 3.0, 4.0]));
}

#[test]
fn one_invalid_processor_hides_all() {
    let list = items(&[("0,0", Some(1.0)), ("0,1", None)]);
    assert_eq!(per_core(&list), Err(Unavailable::NotReported));
}

#[test]
fn power_adds_only_package_domains() {
    let list = items(&[
        ("RAPL_Package0_PKG", Some(15_000.0)),
        ("RAPL_Package0_PP0", Some(9_000.0)),
    ]);
    assert_eq!(package_watts(&list), Ok(15.0));
    assert_eq!(
        package_watts(&items(&[("Battery", Some(1.0))])),
        Err(Unavailable::NoPowerMeter)
    );
}

#[test]
fn zones_are_converted_from_kelvin_and_nonsense_is_skipped() {
    let list = items(&[("a", Some(300.0)), ("b", Some(0.0)), ("c", None)]);
    let zones = thermal_zones(&list).unwrap_or_default();
    assert_eq!(zones.len(), 1);
    assert!((zones[0].celsius - 26.85).abs() < 0.01);
}

#[test]
fn clock_scales_the_base_frequency() {
    assert_eq!(clock(Ok(2000.0), Ok(150.0)), Ok(3000));
    assert_eq!(
        clock(Ok(2000.0), Err(Unavailable::NotMeasuredYet)),
        Err(Unavailable::NotMeasuredYet)
    );
}

#[test]
fn the_processor_has_a_name() {
    let name = model().expect("Windows names the processor");
    assert!(!name.is_empty() && name.trim() == name);
}

#[test]
fn thermal_zones_are_not_opened_while_off() {
    let mut slot: Slot<()> = Slot::Open(());
    let off = zone_source(&mut slot, false, || panic!("opened"));
    assert_eq!(off.err(), Some(Unavailable::ThermalZonesOff));
    assert!(matches!(slot, Slot::Closed));
    assert!(zone_source(&mut slot, true, || Ok(())).is_ok());
}
