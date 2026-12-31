use super::*;

fn text(value: &str) -> Option<OsString> {
    Some(value.into())
}

#[test]
fn the_fake_needs_its_own_data_folder() {
    assert_eq!(fake_value(None, text("off")), None);
    assert_eq!(fake_value(text(""), text("off")), None);
    assert_eq!(fake_value(text("data"), None), None);
    assert_eq!(
        fake_value(text("data"), text("off")).as_deref(),
        Some("off")
    );
    // set but empty is still the fake: nothing of Windows is touched
    assert_eq!(fake_value(text("data"), text("")).as_deref(), Some(""));
}

#[test]
fn each_change_takes_the_next_outcome() {
    let fake = Fake::new("off, cancelled, failed, done", Duration::ZERO);
    let add = || fake.change(AccessChange::Add, None);
    assert_eq!(add(), Outcome::Cancelled);
    assert_eq!(add(), Outcome::Failed);
    assert_eq!(fake.read(), Some(Membership::default()));
    assert_eq!(add(), Outcome::Done);
    let member = fake.read().expect("read");
    assert!(member.in_group && !member.in_token);
    // the list is used up
    assert_eq!(add(), Outcome::Cancelled);
}

#[test]
fn a_removal_leaves_the_token() {
    let fake = Fake::new("active,done", Duration::ZERO);
    assert_eq!(fake.change(AccessChange::Remove, None), Outcome::Done);
    let left = fake.read().expect("read");
    assert!(!left.in_group && left.in_token);
}

#[test]
fn unknown_words_are_off_and_cancelled() {
    let fake = Fake::new("?,?", Duration::ZERO);
    assert_eq!(fake.read(), Some(Membership::default()));
    assert_eq!(fake.change(AccessChange::Add, None), Outcome::Cancelled);
    let unsupported = Fake::new("unsupported", Duration::ZERO).read();
    assert_eq!(unsupported.map(|m| m.supported), Some(false));
}
