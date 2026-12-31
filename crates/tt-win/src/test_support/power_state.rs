//! What the whole system is asked to keep on, as a test sees it.

use windows::Win32::System::Power::{
    CallNtPowerInformation, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SystemExecutionState,
};

/// The requests of all programs together: a bit set by another program cannot be attributed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExecutionState {
    pub system: bool,
    pub display: bool,
}

/// `None` when Windows does not answer.
pub fn execution_state() -> Option<ExecutionState> {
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
    status.is_ok().then_some(ExecutionState {
        system: state & ES_SYSTEM_REQUIRED.0 != 0,
        display: state & ES_DISPLAY_REQUIRED.0 != 0,
    })
}
