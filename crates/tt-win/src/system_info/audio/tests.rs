use super::*;

#[test]
fn the_driver_is_its_description_and_version() {
    let some = |s: &str| Some(s.to_owned());
    assert_eq!(
        described(some("Audio"), some("1.2")),
        Ok("Audio 1.2".into())
    );
    assert_eq!(described(some("Audio"), None), Ok("Audio".into()));
    assert_eq!(described(None, some("1.2")), Err(Unavailable::NotReported));
}

#[test]
fn reading_this_pc_marks_at_most_one_default_each_way() {
    let devices = read().expect("reads").devices;
    for way in [AudioDirection::Output, AudioDirection::Input] {
        let defaults = devices
            .iter()
            .filter(|d| d.direction == way && d.is_default);
        assert!(defaults.count() <= 1);
    }
}
