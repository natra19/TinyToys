use super::*;

#[test]
fn the_private_folder_is_new_and_goes_away_with_its_file() {
    let first = PrivateFolder::new().expect("created");
    let second = PrivateFolder::new().expect("created");
    assert_ne!(first.0, second.0);
    let path = first.0.clone();
    std::fs::write(path.join("layout.json"), "x").expect("written");
    drop(first);
    assert!(!path.exists());
}

#[test]
fn a_network_target_has_no_name() {
    let target = ShellTarget::File(PathBuf::from(r"\\invented\share\a.lnk"));
    assert_eq!(display_name(&target), None);
}

/// With `TT_REAL_START=1`: reads this PC's pins, read only, and prints counts only.
#[test]
fn the_real_export_parses_when_asked_for() {
    if std::env::var_os("TT_REAL_START").is_none() {
        return;
    }
    let bytes = export_start_layout().expect("exported");
    let pins = tt_core::quick_access::parse_pins(&bytes);
    let named = pins
        .iter()
        .filter_map(|pin| match pin {
            tt_core::quick_access::Pin::App(id) => display_name(&ShellTarget::App(id.clone())),
            tt_core::quick_access::Pin::Link(path) => {
                let (name, rest) = path.strip_prefix('%')?.split_once('%')?;
                let path = format!("{}{rest}", std::env::var(name).ok()?);
                display_name(&ShellTarget::File(PathBuf::from(path)))
            }
        })
        .count();
    println!("pins {}, named {named}", pins.len());
    assert!(!pins.is_empty());
}
