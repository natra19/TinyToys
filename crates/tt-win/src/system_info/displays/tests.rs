use super::*;

#[test]
fn the_edid_key_follows_the_interface_path() {
    let key = enum_key(r"\\?\DISPLAY#ABC1234#5&1&0&UID1#{e6f07b5f}");
    assert_eq!(
        key.as_deref(),
        Some(r"SYSTEM\CurrentControlSet\Enum\DISPLAY\ABC1234\5&1&0&UID1\Device Parameters")
    );
    for bad in ["", r"\\.\DISPLAY1", r"\\?\USB#a#b", r"\\?\DISPLAY#a"] {
        assert_eq!(enum_key(bad), None, "{bad}");
    }
}

#[test]
fn hdr_is_not_the_advanced_color_bit() {
    assert_eq!(hdr(0b1, 1), Hdr::Unsupported);
    assert_eq!(hdr(HDR_SUPPORTED, 0), Hdr::Off);
    assert_eq!(hdr(HDR_SUPPORTED | HDR_ENABLED, 0), Hdr::On);
    assert_eq!(hdr(HDR_SUPPORTED, HDR_MODE), Hdr::On);
}

#[test]
fn scale_and_connection() {
    assert_eq!(scale(144), 150);
    assert_eq!(scale(120), 125);
    assert_eq!(connection(5), Ok("HDMI".into()));
    assert_eq!(connection(i32::MIN), Ok("Built-in".into()));
    assert_eq!(connection(-1), Err(Unavailable::NotReported));
}
