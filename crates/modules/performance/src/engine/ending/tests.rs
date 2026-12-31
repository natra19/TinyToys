use super::*;

#[test]
fn a_member_that_is_exiting_when_ended_counts_as_ended() {
    let results = [
        Ok(()),
        Err(ProcessError::Gone),
        Err(ProcessError::AccessDenied),
    ];
    assert_eq!(tally(results.into_iter()), (2, 1));
}
