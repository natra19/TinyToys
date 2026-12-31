//! Telling a screen reader what is selected: the window's name is the text, marked as a
//! polite live region.

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CLSID_AccPropServices, IAccPropServices, LiveSetting_Property_GUID, NotifyWinEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, EVENT_OBJECT_LIVEREGIONCHANGED, EVENT_OBJECT_NAMECHANGE, OBJID_CLIENT,
    SetWindowTextW,
};
use windows::core::HSTRING;

use tt_core::capture::Rect;

const POLITE: i32 = 1;

pub(super) fn text(selection: Rect) -> String {
    format!(
        "Selection {} by {} at {}, {}",
        selection.width, selection.height, selection.origin.x, selection.origin.y
    )
}

/// The accessibility service of this thread; without it the name is still set.
pub(super) struct Announcer {
    services: Option<IAccPropServices>,
    initialized: bool,
}

impl Announcer {
    pub(super) fn new() -> Self {
        // SAFETY: balanced in `drop` when it succeeds.
        let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        // SAFETY: standard in-process activation.
        let services =
            unsafe { CoCreateInstance(&CLSID_AccPropServices, None, CLSCTX_INPROC_SERVER) }
                .inspect_err(|error: &windows::core::Error| {
                    tracing::warn!(code = error.code().0, "no live region for the overlay");
                })
                .ok();
        Self {
            services,
            initialized,
        }
    }

    pub(super) fn mark_live(&self, window: HWND) {
        let Some(services) = &self.services else {
            return;
        };
        let polite = VARIANT::from(POLITE);
        // SAFETY: our own window; the value is read during the call.
        let set = unsafe {
            services.SetHwndProp(
                window,
                OBJID_CLIENT.0 as u32,
                CHILDID_SELF,
                LiveSetting_Property_GUID,
                &polite,
            )
        };
        if let Err(error) = set {
            tracing::warn!(code = error.code().0, "could not mark the live region");
        }
    }

    /// Removes what `mark_live` put on a window that is about to go.
    pub(super) fn forget(&self, window: HWND) {
        if let Some(services) = &self.services {
            // SAFETY: the same window and property.
            let _ = unsafe {
                services.ClearHwndProps(
                    window,
                    OBJID_CLIENT.0 as u32,
                    CHILDID_SELF,
                    &[LiveSetting_Property_GUID],
                )
            };
        }
    }

    pub(super) fn say(&self, window: HWND, text: &str) {
        // SAFETY: our own window; the string lives through the call.
        unsafe {
            if let Err(error) = SetWindowTextW(window, &HSTRING::from(text)) {
                tracing::warn!(code = error.code().0, "could not name the overlay");
                return;
            }
            for event in [EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_LIVEREGIONCHANGED] {
                NotifyWinEvent(event, window, OBJID_CLIENT.0, CHILDID_SELF as i32);
            }
        }
    }
}

impl Drop for Announcer {
    fn drop(&mut self) {
        // Released before the apartment goes.
        self.services = None;
        if self.initialized {
            // SAFETY: matches the successful `CoInitializeEx` of this thread.
            unsafe { CoUninitialize() };
        }
    }
}
