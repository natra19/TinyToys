use super::*;

#[test]
fn only_real_adapters_with_a_connector_are_listed() {
    assert!(physical(HARDWARE | CONNECTOR));
    assert!(!physical(HARDWARE));
    assert!(!physical(CONNECTOR));
    assert!(!physical(HARDWARE | CONNECTOR | FILTER));
}

#[test]
fn a_disconnected_adapter_has_no_link_speed() {
    let name: Vec<u16> = "Card\0junk".encode_utf16().collect();
    let down = adapter(&name, WIFI, false, 1000);
    assert_eq!(down.description, "Card");
    assert_eq!(down.kind, NetworkKind::WiFi);
    assert_eq!(down.state, Ok(LinkState::Disconnected));
    assert_eq!(down.link_speed_bps, Err(Unavailable::NotReported));
    assert_eq!(adapter(&name, 1, true, 1000).link_speed_bps, Ok(1000));
    assert_eq!(link_speed(true, u64::MAX), Err(Unavailable::NotReported));
}

#[test]
fn reading_this_pc_gives_a_well_formed_section() {
    let info = read().expect("reads");
    assert!(info.adapters.iter().all(|a| !a.description.is_empty()));
}
