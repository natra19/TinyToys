use super::*;

#[test]
fn virtual_and_software_adapters_are_not_listed() {
    assert!(physical(r"PCI\VEN_10DE&DEV_1\3"));
    assert!(physical(r"ACPI\QCOM\0"));
    assert!(!physical(r"ROOT\DISPLAY\0000"));
    assert!(!physical(r"SWD\DRIVERENUM\x"));
}
