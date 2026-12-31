use super::*;

#[test]
fn bluetooth_nodes_are_told_apart_by_their_enumerator() {
    use Bluetooth::{Adapter, Other, Paired};
    for (id, kind) in [
        (r"USB\VID_0000&PID_0000\X", Adapter),
        (r"BTHENUM\Dev_000000000000\X", Paired),
        (r"BTHLE\DEV_000000000000\X", Paired),
        (r"BTHENUM\{0000}_LOCALMFG\X", Other),
        (r"BTHLEDEVICE\{0000}\X", Other),
        (r"BTH\MS_BTHPAN\X", Other),
    ] {
        assert_eq!(bluetooth_kind(id), kind, "{id}");
    }
}

#[test]
fn paired_names_are_listed_once_and_left_out_of_debug() {
    let paired = distinct(vec!["SENTINEL".into(), "SENTINEL".into()]);
    assert_eq!(paired.len(), 1);
    assert!(!format!("{paired:?}").contains("SENTINEL"));
}

#[test]
fn only_lasting_problems_are_shown() {
    let has = DN_HAS_PROBLEM.0;
    assert_eq!(shown_problem(has, 28), Some(28));
    assert_eq!(shown_problem(has, 22), Some(22));
    assert_eq!(shown_problem(has, 45), None);
    assert_eq!(shown_problem(has, 0), None);
    assert_eq!(shown_problem(0, 28), None);
}

#[test]
fn only_the_video_driver_makes_an_imaging_device_a_camera() {
    assert!(video(Some("usbvideo")));
    assert!(!video(Some("usbscan")));
    assert!(!video(None));
}

#[test]
fn reading_this_pc_gives_well_formed_sections() {
    let cameras = cameras().expect("cameras").cameras;
    assert!(cameras.iter().all(|c| !c.name.is_empty()));
    assert!(bluetooth().expect("bluetooth").paired.is_ok());
    let problems = problem_devices().expect("problems").devices;
    assert!(problems.iter().all(|d| d.code != 0));
}

#[test]
fn a_software_device_is_not_named_by_its_creator() {
    let id: Vec<u16> = r"swd\Made\up".encode_utf16().collect();
    assert!(software(&id));
    assert!(!software(
        &r"USB\VID_0000".encode_utf16().collect::<Vec<_>>()
    ));
    let own = || Some("Someone's phone".to_owned());
    assert_eq!(
        shown_name(true, "Software camera", own).as_deref(),
        Some("Software camera")
    );
    assert_eq!(shown_name(false, "Software camera", own), own());
}
