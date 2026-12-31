use super::*;

fn facts(design: u64, full: Reading<u64>) -> BatteryFacts {
    BatteryFacts {
        design_mwh: Ok(design),
        full_mwh: full,
        cycles: Ok(100),
        chemistry: Ok("Lithium-ion".into()),
    }
}

#[test]
fn wear_is_the_lost_share_of_the_design_capacity() {
    assert_eq!(capacity(facts(100, Ok(75))).wear_percent, Ok(25.0));
    assert_eq!(capacity(facts(100, Ok(110))).wear_percent, Ok(0.0));
    let missing = Err(Unavailable::NotReported);
    assert_eq!(capacity(facts(0, Ok(1))).wear_percent, missing);
    assert!(
        capacity(facts(100, Err(Unavailable::NotReported)))
            .wear_percent
            .is_err()
    );
}

#[test]
fn the_gpu_driver_is_asked_only_without_an_asus_gpu_fan() {
    let both = fans(Some((Ok(2000), Ok(1800))), || panic!("not asked"));
    assert_eq!(both.len(), 2);
    let asleep = fans(None, || vec![Err(Unavailable::Asleep)]);
    assert_eq!(asleep[0].speed, Err(Unavailable::Asleep));
    assert!(fans(None, || vec![Err(Unavailable::NotReported)]).is_empty());
}

#[test]
fn reading_the_battery_of_this_pc_succeeds() {
    assert!(battery().is_ok());
    assert!(cooling().is_ok());
}

#[test]
fn charging_wins_over_the_line_status() {
    assert_eq!(power(1, 8), Some(BatteryPower::Charging));
    assert_eq!(power(1, 1), Some(BatteryPower::PluggedIn));
    assert_eq!(power(0, 1), Some(BatteryPower::OnBattery));
    assert_eq!(power(255, 255), None);
}
