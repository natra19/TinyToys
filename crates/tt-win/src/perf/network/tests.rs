use super::*;

#[test]
fn only_connected_physical_adapters_are_listed() {
    let physical = HARDWARE | CONNECTOR;
    assert!(listed(physical, true, true));
    assert!(!listed(physical | FILTER, true, true));
    assert!(!listed(HARDWARE, true, true));
    assert!(!listed(CONNECTOR, true, true));
    assert!(!listed(physical, false, true));
    assert!(!listed(physical, true, false));
}

#[test]
fn rates_are_bits_over_the_real_elapsed_time() {
    assert_eq!(rate(1_000, 2_000, Duration::from_secs(2)), Ok(4_000.0));
    assert_eq!(rate(5, 5, Duration::from_secs(1)), Ok(0.0));
}

#[test]
fn a_reset_counter_gives_no_rate() {
    assert_eq!(
        rate(2_000, 10, Duration::from_secs(1)),
        Err(Unavailable::NotMeasuredYet)
    );
}
