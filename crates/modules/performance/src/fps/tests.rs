use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::*;

const WAIT: Duration = Duration::from_secs(10);
const OFF: Membership = member(false, false);
const PENDING: Membership = member(true, false);
const ACTIVE: Membership = member(true, true);

const fn member(in_group: bool, in_token: bool) -> Membership {
    Membership {
        in_group,
        in_token,
        supported: true,
    }
}

#[derive(Default)]
struct Windows {
    membership: Option<Membership>,
    outcomes: VecDeque<Outcome>,
    /// What was asked, in order.
    log: Vec<String>,
}

#[derive(Default)]
struct Scripted(Mutex<Windows>);

impl Scripted {
    fn lock(&self) -> MutexGuard<'_, Windows> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl AccessApi for Scripted {
    fn read(&self) -> Option<Membership> {
        let mut windows = self.lock();
        windows.log.push("read".to_owned());
        windows.membership
    }

    fn change(&self, change: AccessChange, owner: Option<isize>) -> Outcome {
        let mut windows = self.lock();
        windows.log.push(format!("{change:?} {owner:?}"));
        let outcome = windows.outcomes.pop_front().expect("an expected change");
        if outcome == Outcome::Done
            && let Some(membership) = &mut windows.membership
        {
            membership.in_group = change == AccessChange::Add;
        }
        outcome
    }
}

struct Run {
    fps: Fps,
    windows: Arc<Scripted>,
    replies: Receiver<Reply>,
    saved: Rc<RefCell<Vec<bool>>>,
}

impl Run {
    fn new(membership: Option<Membership>, outcomes: &[Outcome]) -> Self {
        let windows = Arc::new(Scripted::default());
        {
            let mut state = windows.lock();
            state.membership = membership;
            state.outcomes = outcomes.iter().copied().collect();
        }
        let (sender, replies) = mpsc::channel();
        let post: Post = Arc::new(move |reply| drop(sender.send(reply)));
        let fps = Fps::new(windows.clone(), post);
        let saved = Rc::new(RefCell::new(Vec::new()));
        let (log, order) = (saved.clone(), windows.clone());
        fps.set_saver(move |flag| {
            log.borrow_mut().push(flag);
            order.lock().log.push(format!("save {flag}"));
            true
        });
        Self {
            fps,
            windows,
            replies,
            saved,
        }
    }

    /// The next answer of a worker.
    fn step(&self) {
        let reply = self.replies.recv_timeout(WAIT).expect("an answer");
        self.fps.deliver(reply);
    }

    fn access(&self) -> Option<FpsAccess> {
        self.fps.snapshot().access
    }

    fn opened(membership: Membership, outcomes: &[Outcome]) -> Self {
        let run = Self::new(Some(membership), outcomes);
        run.fps.check();
        run.step();
        run.windows.lock().log.clear();
        run
    }

    fn log(&self) -> Vec<String> {
        self.windows.lock().log.clone()
    }
}

#[test]
fn nothing_is_known_before_the_first_read() {
    let run = Run::new(Some(OFF), &[]);
    assert_eq!(run.access(), None);
    run.fps.check();
    run.step();
    assert_eq!(run.access(), Some(FpsAccess::Off));
}

#[test]
fn the_flag_is_saved_from_a_fresh_read_before_the_add() {
    let run = Run::opened(OFF, &[Outcome::Done]);
    run.fps.turn_on(Some(7));
    assert_eq!(run.access(), Some(FpsAccess::Waiting));
    run.step();
    run.step();
    assert_eq!(run.log(), ["read", "save true", "Add Some(7)", "read"]);
    assert_eq!(run.access(), Some(FpsAccess::SignOutNeeded));
    assert!(run.fps.snapshot().added_by_app);
    assert_eq!(*run.saved.borrow(), [true]);
}

#[test]
fn a_flag_that_cannot_be_saved_launches_nothing() {
    let run = Run::opened(OFF, &[]);
    run.fps.set_saver(|_| false);
    run.fps.turn_on(None);
    run.step();
    assert_eq!(run.log(), ["read"]);
    assert_eq!(run.access(), Some(FpsAccess::Off));
    assert_eq!(run.fps.snapshot().problem, Some(Problem::NotSaved));
    assert!(!run.fps.snapshot().added_by_app);
}

#[test]
fn a_refused_add_clears_the_flag_and_try_again_adds() {
    let run = Run::opened(OFF, &[Outcome::Cancelled, Outcome::Failed]);
    run.fps.turn_on(None);
    run.step();
    run.step();
    assert_eq!(run.access(), Some(FpsAccess::Refused));
    assert_eq!(*run.saved.borrow(), [true, false]);
    run.fps.try_again(None);
    run.step();
    run.step();
    assert_eq!(run.access(), Some(FpsAccess::Blocked));
    assert!(!run.fps.snapshot().added_by_app);
    assert_eq!(run.log().iter().filter(|l| l.starts_with("Add")).count(), 2);
}

#[test]
fn a_removal_keeps_the_flag_while_the_token_has_the_group() {
    let run = Run::opened(ACTIVE, &[Outcome::Cancelled, Outcome::Done]);
    run.fps.stored(true);
    run.fps.remove(None);
    assert_eq!(run.access(), Some(FpsAccess::Removing));
    run.step();
    assert_eq!(run.access(), Some(FpsAccess::Refused));
    run.fps.try_again(None);
    run.step();
    assert_eq!(run.access(), Some(FpsAccess::RemovedUntilSignOut));
    assert!(run.fps.snapshot().added_by_app);
    assert_eq!(run.saved.borrow().len(), 0);
}

#[test]
fn one_change_at_a_time() {
    let run = Run::opened(OFF, &[Outcome::Done]);
    run.fps.turn_on(None);
    run.fps.turn_on(None);
    run.fps.remove(None);
    run.step();
    run.step();
    assert_eq!(run.log(), ["read", "save true", "Add None", "read"]);
    assert!(
        run.replies
            .recv_timeout(Duration::from_millis(100))
            .is_err()
    );
}

/// The account is not in the group yet: that read must not take the flag away.
#[test]
fn a_page_opened_again_during_a_change_keeps_the_flag() {
    let run = Run::opened(OFF, &[Outcome::Done]);
    run.fps.check();
    let early = run.replies.recv_timeout(WAIT).expect("read under way");
    run.fps.turn_on(None);
    // the answer of the earlier opening arrives only now, and the page opens again
    run.fps.deliver(early);
    run.fps.check();
    assert_eq!(run.access(), Some(FpsAccess::Waiting));
    run.step();
    run.fps.check();
    run.step();
    assert_eq!(*run.saved.borrow(), [true]);
    assert_eq!(run.access(), Some(FpsAccess::SignOutNeeded));
    assert!(run.fps.snapshot().added_by_app);
}

#[test]
fn a_member_or_an_unsupported_account_gets_no_prompt() {
    for membership in [
        PENDING,
        Membership {
            supported: false,
            ..OFF
        },
    ] {
        let run = Run::opened(OFF, &[]);
        run.windows.lock().membership = Some(membership);
        run.fps.turn_on(None);
        run.step();
        assert_eq!(run.log(), ["read"]);
        let expected = if membership.supported {
            FpsAccess::SignOutNeeded
        } else {
            FpsAccess::Unsupported
        };
        assert_eq!(run.access(), Some(expected));
    }
}

#[test]
fn a_read_that_fails_is_blocked_until_one_works() {
    let run = Run::new(None, &[]);
    run.fps.check();
    run.step();
    assert_eq!(run.access(), Some(FpsAccess::Blocked));
    assert!(!run.fps.snapshot().added_by_app);
    run.windows.lock().membership = Some(OFF);
    run.fps.try_again(None);
    run.step();
    assert_eq!(run.access(), Some(FpsAccess::Off));
}

#[test]
fn a_denied_capture_offers_removal_and_trying_again_only_looks() {
    let run = Run::opened(ACTIVE, &[]);
    run.fps.stored(true);
    run.fps.set_capture(Some(CaptureStatus::NoGame));
    run.fps.capture_denied();
    assert_eq!(run.access(), Some(FpsAccess::Blocked));
    assert!(run.fps.snapshot().added_by_app);
    run.fps.try_again(None);
    assert_eq!(run.access(), Some(FpsAccess::Active));
    run.step();
    assert_eq!(run.log(), ["read"]);
}

#[test]
fn listeners_hear_each_change_of_the_snapshot_once() {
    let run = Run::opened(ACTIVE, &[]);
    let heard = Rc::new(RefCell::new(Vec::new()));
    let log = heard.clone();
    run.fps
        .subscribe(move |snapshot| log.borrow_mut().push(snapshot.capture));
    run.fps.set_capture(Some(CaptureStatus::Capturing));
    run.fps.set_capture(Some(CaptureStatus::Capturing));
    run.fps.set_capture(Some(CaptureStatus::Stopped));
    run.fps.set_capture(None);
    assert_eq!(
        *heard.borrow(),
        [
            Some(CaptureStatus::Capturing),
            Some(CaptureStatus::Stopped),
            None
        ]
    );
}

#[test]
fn a_refused_removal_keeps_fps_and_is_forgotten_when_the_page_opens_again() {
    for outcome in [Outcome::Cancelled, Outcome::Failed] {
        let run = Run::opened(ACTIVE, &[outcome]);
        run.fps.stored(true);
        run.fps.remove(None);
        run.step();
        assert_eq!(run.access(), Some(FpsAccess::Refused));
        assert!(run.fps.snapshot().usable, "{outcome:?}");
        run.fps.check();
        assert_eq!(run.access(), Some(FpsAccess::Active));
        run.step();
        assert_eq!(run.access(), Some(FpsAccess::Active));
    }
}

#[test]
fn a_read_that_fails_before_an_add_is_said_as_such() {
    let run = Run::opened(OFF, &[]);
    run.windows.lock().membership = None;
    run.fps.turn_on(None);
    run.step();
    assert_eq!(run.fps.snapshot().problem, Some(Problem::Unread));
    assert_eq!(run.access(), Some(FpsAccess::Off));
}
