use super::*;

#[test]
fn only_microsofts_storage_drivers_count_as_microsofts() {
    for service in ["stornvme", "storahci", "USBSTOR", "UASPStor"] {
        assert_eq!(classify(Some(service)), Driver::Microsoft, "{service}");
    }
    for service in ["iaStorVD", "iaStorAC", "nvraid", "secnvme"] {
        assert_eq!(classify(Some(service)), Driver::Vendor, "{service}");
    }
    assert_eq!(classify(None), Driver::Unknown);
}

#[test]
fn a_vendor_driver_is_asked_only_when_allowed_and_an_unknown_one_never() {
    for allowed in [false, true] {
        assert_eq!(may_ask(Driver::Microsoft, allowed), Ok(()));
        assert_eq!(
            may_ask(Driver::Unknown, allowed),
            Err(Unavailable::DiskDriverUnknown)
        );
    }
    assert_eq!(may_ask(Driver::Vendor, true), Ok(()));
    assert_eq!(may_ask(Driver::Vendor, false), Err(Unavailable::DiskDriver));
}
