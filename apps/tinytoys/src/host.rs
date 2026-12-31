//! What modules ask of the app. Requests are queued and handled from the event loop, so that a
//! module calling back from inside one of its methods cannot re-enter the app. Questions are
//! answered at once from a copy of the general settings.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use tt_core::settings::{General, Theme};
use tt_core::{AppHost, Appearance, ModuleId, Notice, SettingsEdit};

pub(crate) enum Request {
    Notice(ModuleId, Notice),
    Refresh,
    OpenSettings(ModuleId),
    EditSettings(SettingsEdit),
    Failed(ModuleId),
}

pub(crate) struct HostQueue {
    queue: RefCell<VecDeque<Request>>,
    /// Asks for [`HostQueue::next`] to be called soon.
    wake: Box<dyn Fn()>,
    theme: Cell<Theme>,
    play_sounds: Cell<bool>,
}

impl HostQueue {
    pub(crate) fn new(wake: impl Fn() + 'static) -> Self {
        Self {
            queue: RefCell::default(),
            wake: Box::new(wake),
            theme: Cell::default(),
            play_sounds: Cell::new(true),
        }
    }

    pub(crate) fn publish(&self, general: &General) {
        self.theme.set(general.theme);
        self.play_sounds.set(general.play_sounds);
    }

    pub(crate) fn next(&self) -> Option<Request> {
        self.queue.borrow_mut().pop_front()
    }

    fn push(&self, request: Request) {
        self.queue.borrow_mut().push_back(request);
        (self.wake)();
    }
}

impl AppHost for HostQueue {
    fn show_notice(&self, from: ModuleId, notice: Notice) {
        self.push(Request::Notice(from, notice));
    }

    fn refresh_status(&self) {
        self.push(Request::Refresh);
    }

    fn open_settings(&self, page: ModuleId) {
        self.push(Request::OpenSettings(page));
    }

    fn edit_settings(&self, edit: SettingsEdit) {
        self.push(Request::EditSettings(edit));
    }

    fn report_failure(&self, module: ModuleId) {
        self.push(Request::Failed(module));
    }

    fn appearance(&self) -> Appearance {
        crate::theme::current(self.theme.get())
    }

    fn play_sounds(&self) -> bool {
        self.play_sounds.get()
    }
}
