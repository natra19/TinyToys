use super::*;

#[test]
fn a_failure_marks_the_step_it_stopped_in_and_closes() {
    let trace = Trace::default();
    trace.begin("", "GET", "https://example.com/".into());
    trace.phase(Phase::Resolving, 0);
    trace.phase(Phase::Connecting, 0);
    trace.fail("Could not connect to the server.", false);
    trace.note("late");
    trace.fail("again", true);
    let got = trace.snapshot();
    let exchange = &got.exchanges[0];
    assert_eq!(exchange.failed, Some(Step::Connect));
    assert!(exchange.spans.iter().all(|s| s.took.is_some()));
    let last = got.events.last().expect("events");
    assert!(last.failed);
    assert_eq!(
        last.text,
        "Failed during connect: Could not connect to the server."
    );
}

#[test]
fn a_running_send_shows_how_far_it_got() {
    let trace = Trace::default();
    trace.begin("", "GET", "https://example.com/".into());
    trace.phase(Phase::Waiting, 0);
    let got = trace.snapshot();
    assert!(got.exchanges[0].spans[0].took.is_some());
    assert!(got.exchanges[0].end.is_none());
    trace.fail("", true);
    assert_eq!(
        trace.snapshot().events.last().expect("events").text,
        "Cancelled during waiting"
    );
}
