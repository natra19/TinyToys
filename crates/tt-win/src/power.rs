//! A power request: Windows does not sleep from being idle while one is held.
//!
//! The request belongs to a kernel handle of this process, so no thread has to stay alive for
//! it and it ends with the process.

use windows::Win32::System::Power::{
    PowerClearRequest, PowerCreateRequest, PowerRequestDisplayRequired, PowerRequestSystemRequired,
    PowerSetRequest,
};
use windows::Win32::System::SystemServices::POWER_REQUEST_CONTEXT_VERSION;
use windows::Win32::System::Threading::{
    POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
};
use windows::core::PWSTR;

use crate::OsError;
use crate::handle::{OwnedHandle, wide};

#[derive(Debug, thiserror::Error)]
pub enum PowerError {
    /// Nothing is held.
    #[error("power request: {0}")]
    NotHeld(#[source] OsError),
    /// Only the screen may turn off: `held` still keeps the system running.
    #[error("screen request: {source}")]
    Screen { held: Held, source: OsError },
}

/// A request object that asks for nothing yet.
#[derive(Debug)]
pub struct PowerRequest(OwnedHandle);

impl PowerRequest {
    /// `reason` is what `powercfg /requests` shows.
    pub fn new(reason: &str) -> Result<Self, PowerError> {
        let mut reason = wide(reason);
        let context = REASON_CONTEXT {
            Version: POWER_REQUEST_CONTEXT_VERSION,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 {
                SimpleReasonString: PWSTR(reason.as_mut_ptr()),
            },
        };
        // SAFETY: the context and its NUL-terminated string outlive the call.
        let handle = unsafe { PowerCreateRequest(&context) }.map_err(PowerError::NotHeld)?;
        Ok(Self(OwnedHandle(handle)))
    }

    /// Asks Windows to keep the system running, the screen on, or both.
    pub fn set(self, system: bool, display: bool) -> Result<Held, PowerError> {
        let mut held = Held {
            request: self.0,
            system: false,
            display: false,
        };
        if system {
            // SAFETY: a power request handle owned by `held`.
            unsafe { PowerSetRequest(held.request.0, PowerRequestSystemRequired) }
                .map_err(PowerError::NotHeld)?;
            held.system = true;
        }
        if display {
            // SAFETY: as above.
            let set = unsafe { PowerSetRequest(held.request.0, PowerRequestDisplayRequired) };
            match set {
                Ok(()) => held.display = true,
                Err(source) if system => return Err(PowerError::Screen { held, source }),
                Err(source) => return Err(PowerError::NotHeld(source)),
            }
        }
        Ok(held)
    }
}

/// A request in force; dropping it clears and closes it.
#[derive(Debug)]
pub struct Held {
    request: OwnedHandle,
    system: bool,
    display: bool,
}

impl Drop for Held {
    fn drop(&mut self) {
        let asked = [
            (self.display, PowerRequestDisplayRequired),
            (self.system, PowerRequestSystemRequired),
        ];
        for (set, kind) in asked {
            if set {
                // SAFETY: the handle is closed only after this, when `request` is dropped.
                if let Err(error) = unsafe { PowerClearRequest(self.request.0, kind) } {
                    // closing the handle ends the request all the same
                    tracing::warn!(code = error.code().0, "power request not cleared");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
