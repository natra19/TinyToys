use std::cell::RefCell;

use super::*;

fn run(second: Result<(), u8>) -> (Result<(), u8>, Vec<&'static str>) {
    let calls = RefCell::new(Vec::new());
    let step = |name: &'static str, result: Result<(), u8>| {
        calls.borrow_mut().push(name);
        result
    };
    let result = pair(
        || step("first", Ok(())),
        || step("second", second),
        || step("undo", Err(9)),
    );
    (result, calls.into_inner())
}

#[test]
fn a_failed_second_step_undoes_the_first_and_reports_its_own_error() {
    assert_eq!(run(Err(2)), (Err(2), vec!["first", "second", "undo"]));
    assert_eq!(run(Ok(())), (Ok(()), vec!["first", "second"]));
}

#[test]
fn every_priority_has_its_own_class() {
    for (priority, class) in CLASSES {
        assert_eq!(class_of(priority), class);
    }
}

#[test]
fn a_change_that_does_not_take_puts_the_class_back() {
    let restored = RefCell::new(Vec::new());
    let put_back = |class| restored.borrow_mut().push(class);
    assert_eq!(keeping_class(32, || Err(1), put_back), Err(1));
    assert_eq!(keeping_class(0, || Err(2), put_back), Err(2));
    assert_eq!(keeping_class(64, || Ok::<_, u8>(()), put_back), Ok(()));
    assert_eq!(restored.into_inner(), [32]);
}
