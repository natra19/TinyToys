use std::sync::mpsc;
use std::time::Duration;

use super::*;

#[test]
fn a_stuck_call_is_abandoned_told_so_and_blocks_new_ones_until_it_returns() {
    static LANE: Lane = Lane::new("tt-test");
    let (release, wait) = mpsc::channel::<()>();
    let (done, finished) = mpsc::channel::<bool>();
    let stuck = LANE.run(Duration::from_millis(20), move |cancel| {
        let _ = wait.recv();
        let _ = done.send(cancel.is_cancelled());
    });
    assert_eq!(stuck, Err(Stall::Timeout));
    assert_eq!(LANE.run(Duration::from_secs(1), |_| 2), Err(Stall::Busy));
    release.send(()).expect("release");
    assert!(
        finished.recv().expect("finished"),
        "the job must see the cancellation"
    );
    while LANE.stuck.load(Ordering::SeqCst) != 0 {
        thread::yield_now();
    }
    assert_eq!(LANE.run(Duration::from_secs(1), |_| 3), Ok(3));
}
