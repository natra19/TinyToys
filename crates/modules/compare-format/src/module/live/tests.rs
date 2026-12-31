use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use super::{Live, Saves};
use crate::window::Desktop;

#[test]
fn a_stop_does_not_wait_for_work_but_a_save_still_finishes() {
    let saves = Saves::default();
    let live = Live::start(Arc::new(|_| {}), saves.clone()).expect("threads");
    let (release, held) = mpsc::channel::<()>();
    // a crate call that cannot be stopped, with a save behind it
    live.run(Box::new(move || {
        let _ = held.recv_timeout(Duration::from_secs(30));
    }));
    let written = Arc::new(AtomicBool::new(false));
    let flag = written.clone();
    live.save(Box::new(move || flag.store(true, Ordering::SeqCst)));

    let before = Instant::now();
    drop(live);
    assert!(
        before.elapsed() < Duration::from_secs(1),
        "{:?}",
        before.elapsed()
    );
    assert!(!written.load(Ordering::SeqCst));

    release.send(()).expect("the worker is still there");
    saves.wait();
    assert!(written.load(Ordering::SeqCst), "the save was lost");
}
