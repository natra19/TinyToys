use super::*;

#[test]
fn windows_11_is_decided_by_the_build() {
    let name = "Windows 10 Pro".to_owned();
    assert_eq!(edition(name.clone(), Some(22000)), "Windows 11 Pro");
    assert_eq!(edition(name.clone(), Some(19045)), "Windows 10 Pro");
    assert_eq!(edition(name, None), "Windows 10 Pro");
}

#[test]
fn the_build_carries_its_revision() {
    assert_eq!(full_build("26100".into(), Some(12)), "26100.12");
    assert_eq!(full_build("26100".into(), None), "26100");
}

#[test]
fn tpm_answers() {
    assert_eq!(tpm_from(0, 2), Ok(Tpm::Version("2.0".into())));
    assert_eq!(tpm_from(0x8028_400F, 0), Ok(Tpm::NotPresent));
    assert_eq!(tpm_from(1, 2), Err(Unavailable::Failed));
}
