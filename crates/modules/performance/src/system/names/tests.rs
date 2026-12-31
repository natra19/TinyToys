use super::*;

#[test]
fn marks_and_the_clock_leave_a_processor_name() {
    assert_eq!(
        device("Intel(R) Core(TM) i7-9750H CPU @ 2.60GHz"),
        "Intel Core i7-9750H"
    );
    assert_eq!(
        device("AMD Ryzen 7 6800H with Radeon Graphics"),
        "AMD Ryzen 7 6800H with Radeon Graphics"
    );
    assert_eq!(device("13th Gen Intel® Core™ i5"), "13th Gen Intel Core i5");
    assert_eq!(device("Example@3.30GHz"), "Example");
    assert_eq!(device(""), "");
}

#[test]
fn a_pc_is_named_by_maker_and_model_once() {
    let name = |maker, model| pc(maker, model);
    assert_eq!(
        name(Some("ASUSTeK COMPUTER INC."), Some("ASUS TUF A15")),
        Some("ASUS TUF A15".into())
    );
    assert_eq!(
        name(Some("Dell Inc."), Some("XPS 15")),
        Some("Dell XPS 15".into())
    );
    assert_eq!(name(None, Some("EX507")), Some("EX507".into()));
    assert_eq!(
        name(Some("Example Co., Ltd."), None),
        Some("Example".into())
    );
    assert_eq!(name(None, None), None);
}
