use super::*;

#[test]
fn the_rate_sign_wins_over_the_flags() {
    let discharging_online = DISCHARGING;
    assert_eq!(
        state(Ok(0), discharging_online, true),
        Ok(BatteryState::Idle)
    );
    assert_eq!(state(Ok(900), 0, true), Ok(BatteryState::Charging));
    assert_eq!(state(Ok(-900), 0, true), Ok(BatteryState::Discharging));
}

#[test]
fn without_a_rate_the_flags_decide() {
    let unknown = Err(Unavailable::NotReported);
    assert_eq!(state(unknown, CHARGING, true), Ok(BatteryState::Charging));
    assert_eq!(
        state(unknown, DISCHARGING, false),
        Ok(BatteryState::Discharging)
    );
    assert_eq!(state(unknown, 0, false), Err(Unavailable::NotReported));
}
