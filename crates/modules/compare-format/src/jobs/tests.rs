use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::window::fake::Fake;

type Seen = Rc<RefCell<Vec<Result<u32, Crashed>>>>;

fn setup() -> (Rc<Fake>, Jobs, Seen) {
    let desktop = Rc::new(Fake::default());
    let jobs = Jobs::new(desktop.clone());
    (desktop, jobs, Rc::default())
}

fn submit(jobs: &Jobs, seen: &Seen, work: impl FnOnce(&AtomicBool) -> u32 + Send + 'static) {
    let seen = seen.clone();
    jobs.submit(Slot::Format, work, move |r| seen.borrow_mut().push(r));
}

#[test]
fn a_newer_job_in_a_slot_drops_the_older_one() {
    let (desktop, jobs, seen) = setup();
    submit(&jobs, &seen, |_| 1);
    desktop.run_jobs();
    // finished but not yet handed over
    submit(&jobs, &seen, |_| 2);
    desktop.run_jobs();
    jobs.drain();
    assert_eq!(*seen.borrow(), [Ok(2)]);
    assert!(!jobs.busy());
}

#[test]
fn a_cancelled_job_does_not_run() {
    let (desktop, jobs, seen) = setup();
    submit(&jobs, &seen, |_| panic!("not to be run"));
    jobs.cancel_all();
    desktop.run_jobs();
    jobs.drain();
    assert!(seen.borrow().is_empty());
}

#[test]
fn a_panic_comes_back_as_crashed() {
    let (desktop, jobs, seen) = setup();
    submit(&jobs, &seen, |_| panic!("a parser bug"));
    desktop.run_jobs();
    jobs.drain();
    assert_eq!(*seen.borrow(), [Err(Crashed)]);
}

#[test]
fn a_dropped_runner_cancels_what_is_queued() {
    let (desktop, jobs, seen) = setup();
    submit(&jobs, &seen, |_| panic!("not to be run"));
    drop(jobs);
    desktop.run_jobs();
    assert!(seen.borrow().is_empty());
}
