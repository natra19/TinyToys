//! The Slint event loop on its own thread, with the hotkey that opens the popup as in the app.

use std::cell::RefCell;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use slint::winit_030::SlintEvent;
use slint::winit_030::winit::event_loop::EventLoop;
use slint::winit_030::winit::platform::windows::EventLoopBuilderExtWindows;
use tt_win::focus::Target;
use tt_win::input::{Modifiers, held_modifiers};
use tt_win::system_window::{SystemEvent, SystemWindow};
use tt_win::test_support::{
    DesktopSession, EditKind, TestWindow, WindowOptions, chord, pump_until,
};

use crate::demo;
use crate::popup::{PopupError, PopupEvent};

pub(crate) const VK_TAB: u16 = 0x09;
pub(crate) const VK_ENTER: u16 = 0x0D;
pub(crate) const VK_ESCAPE: u16 = 0x1B;
pub(crate) const VK_RIGHT: u16 = 0x27;
pub(crate) const VK_DOWN: u16 = 0x28;
const VK_F9: u16 = 0x78;
const HOTKEY: Modifiers = Modifiers {
    ctrl: true,
    alt: true,
    shift: true,
    win: false,
};
const PATIENCE: Duration = Duration::from_secs(5);

/// What the hotkey opens next.
static NEXT: Mutex<(&str, bool)> = Mutex::new(("current", false));
static EVENTS: OnceLock<Sender<PopupEvent>> = OnceLock::new();

thread_local! {
    static SLOT: demo::Shared = demo::Shared::default();
    static SYSTEM: RefCell<Option<(SystemWindow, tt_win::hotkeys::Hotkey)>> = RefCell::default();
}

fn open_next() -> Result<(), PopupError> {
    let (state, dark) = *NEXT.lock().expect("scenario");
    SLOT.with(|slot| {
        slot.borrow_mut().take();
        demo::open(slot, state, dark, |event| {
            if let Some(events) = EVENTS.get() {
                let _ = events.send(event.clone());
            }
        })
    })
}

/// Runs `job` on the UI thread and waits for its result.
pub(crate) fn on_ui<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> T {
    let (sender, receiver) = mpsc::channel();
    slint::invoke_from_event_loop(move || {
        let _ = sender.send(job());
    })
    .expect("event loop");
    receiver
        .recv_timeout(PATIENCE)
        .expect("the UI thread answers")
}

pub(crate) fn with_popup<T: Send + 'static>(
    job: impl FnOnce(&crate::popup::Popup) -> T + Send + 'static,
) -> Option<T> {
    on_ui(move || SLOT.with(|slot| slot.borrow().as_ref().map(job)))
}

pub(crate) fn drop_popup() {
    on_ui(|| {
        SLOT.with(|slot| slot.borrow_mut().take());
    });
}

fn start_loop() -> Result<(), String> {
    let (ready, started) = mpsc::channel();
    thread::spawn(move || {
        let mut builder = EventLoop::<SlintEvent>::with_user_event();
        builder.with_any_thread(true);
        let selected = slint::BackendSelector::new()
            .backend_name("winit".into())
            .with_winit_event_loop_builder(builder)
            .select();
        if let Err(error) = selected {
            let _ = ready.send(Err(error.to_string()));
            return;
        }
        let system = SystemWindow::new("tt-test-popup", |event| {
            if matches!(event, SystemEvent::Hotkey(_))
                && let Err(error) = open_next()
            {
                eprintln!("popup not opened: {error}");
            }
        });
        let registered = system.map_err(|e| e.to_string()).and_then(|system| {
            let hotkey = system
                .register_hotkey(1, HOTKEY, VK_F9)
                .map_err(|e| e.to_string())?;
            SYSTEM.set(Some((system, hotkey)));
            Ok(())
        });
        let _ = slint::invoke_from_event_loop(move || {
            let _ = ready.send(registered);
        });
        if let Err(error) = slint::run_event_loop_until_quit() {
            eprintln!("event loop: {error}");
        }
    });
    started.recv_timeout(PATIENCE).map_err(|e| e.to_string())?
}

/// The test's hold on the desktop: the previous window and the popup's events.
pub(crate) struct Desk {
    pub(crate) previous: TestWindow,
    pub(crate) session: DesktopSession,
    events: Receiver<PopupEvent>,
}

impl Desk {
    /// Once per process: the event loop cannot be started twice.
    pub(crate) fn start() -> Result<Desk, String> {
        let session = DesktopSession::acquire().map_err(|e| e.to_string())?;
        let (sender, events) = mpsc::channel();
        EVENTS.set(sender).map_err(|_| "already started")?;
        start_loop()?;
        let previous = TestWindow::open(EditKind::Edit, WindowOptions::default())?;
        Ok(Desk {
            previous,
            session,
            events,
        })
    }

    pub(crate) fn previous_target(&self) -> Target {
        self.previous.target().expect("test window")
    }

    /// Presses the hotkey in the previous window and waits for the popup to have the keyboard.
    pub(crate) fn open(&self, state: &'static str, dark: bool) -> Result<Target, String> {
        *NEXT.lock().expect("scenario") = (state, dark);
        while self.events.try_recv().is_ok() {}
        if !self.previous.focus() {
            return Err("the test window did not get the focus".into());
        }
        chord(&self.session, &self.previous_target(), HOTKEY, VK_F9)?;
        let mut popup = None;
        let ready = pump_until(PATIENCE, || {
            popup = with_popup(|popup| popup.window_id())
                .flatten()
                .and_then(Target::from_window)
                .filter(Target::is_foreground);
            popup.is_some() && !held_modifiers().any()
        });
        match popup {
            Some(popup) if ready => Ok(popup),
            _ => Err(format!("the popup did not take the keyboard ({state})")),
        }
    }

    pub(crate) fn press(&self, popup: &Target, vk: u16) -> Result<(), String> {
        chord(&self.session, popup, Modifiers::NONE, vk)
    }

    /// Waits for an event, passing over the others.
    pub(crate) fn expect(&self, wanted: impl Fn(&PopupEvent) -> bool) -> Result<(), String> {
        let mut passed = Vec::new();
        loop {
            match self.events.recv_timeout(PATIENCE) {
                Ok(event) if wanted(&event) => return Ok(()),
                Ok(event) => passed.push(event),
                Err(_) => return Err(format!("expected event did not come; got {passed:?}")),
            }
        }
    }
}
