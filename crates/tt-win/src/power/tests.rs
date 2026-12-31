//! The real request of this process. It changes no setting and lasts for the test only.

use windows::Win32::System::Power::{
    CallNtPowerInformation, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SystemExecutionState,
};

use std::sync::{Mutex, MutexGuard, PoisonError};

use super::*;

/// The state is the system's: two of these tests at once would see each other.
fn alone() -> MutexGuard<'static, ()> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the whole system is asked for right now; other programs add to it.
fn execution_state() -> u32 {
    let mut state = 0u32;
    // SAFETY: the output buffer is a `u32`, as this level writes, and its size is passed.
    let status = unsafe {
        CallNtPowerInformation(
            SystemExecutionState,
            None,
            0,
            Some((&raw mut state).cast()),
            size_of::<u32>() as u32,
        )
    };
    assert!(status.is_ok(), "{status:?}");
    state
}

/// The bits of `asked` that nobody else held before: only those say anything about us.
fn observable(before: u32, asked: u32) -> u32 {
    let free = asked & !before;
    if free != asked {
        println!("not observable here: another program already asks, state {before:#x}");
    }
    free
}

#[test]
fn a_request_is_created_set_and_cleared_without_elevation() {
    let _alone = alone();
    let before = execution_state();
    let request = PowerRequest::new("TinyToys Awake test").expect("create");
    let held = request.set(true, true).expect("set");
    let during = execution_state();
    drop(held);
    let after = execution_state();
    println!("execution state before {before:#x}, during {during:#x}, after {after:#x}");
    let ours = observable(before, ES_SYSTEM_REQUIRED.0 | ES_DISPLAY_REQUIRED.0);
    assert_eq!(during & ours, ours, "the request shows in the system state");
    assert_eq!(after & ours, 0, "nothing is held after drop");
}

#[test]
fn a_system_request_alone_is_held_and_released() {
    let _alone = alone();
    let before = execution_state();
    let held = PowerRequest::new("TinyToys Awake test")
        .expect("create")
        .set(true, false)
        .expect("set");
    let ours = observable(before, ES_SYSTEM_REQUIRED.0);
    assert_eq!(execution_state() & ours, ours);
    drop(held);
    assert_eq!(execution_state() & ours, 0);
}
