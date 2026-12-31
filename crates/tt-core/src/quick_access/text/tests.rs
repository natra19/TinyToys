use super::*;

#[test]
fn counts_and_states_read_well() {
    assert_eq!(deleted_group("A", 1), "Deleted A and 1 pin");
    assert_eq!(deleted_group("A", 0), "Deleted A");
    assert_eq!(
        accessible_name("Calc", "Work", ItemState::Running),
        "Calc, Work, running"
    );
    assert_eq!(
        launch_failed("x", LaunchError::NoApp),
        "Couldn't open “x”. No app can open this file."
    );
}
