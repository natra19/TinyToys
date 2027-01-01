//! What both tabs use: the module's services, the jobs, notices, the toast, the clipboard and
//! `Working…`.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use slint::{ComponentHandle, Weak as UiWeak};
use tt_core::settings::{CompareFormat, CompareTab};
use tt_core::{ModuleContext, ModuleId};

use super::{Desktop, TimerKind};
use crate::jobs::{Crashed, Jobs, Slot};
use crate::ui::{CompareWindow, ViewerView};
use crate::viewer::{Indexed, Viewer};

/// How long work may take before `Working…` appears.
pub(crate) const WORKING_AFTER: Duration = Duration::from_millis(150);

type WorkingHook = Box<dyn Fn(bool)>;

/// What the module lends the window.
#[derive(Clone)]
pub(crate) struct Services {
    pub(crate) desktop: Rc<dyn Desktop>,
    pub(crate) context: ModuleContext,
    /// Asks the module to close the window; called later, never from inside a callback.
    pub(crate) close: Rc<dyn Fn()>,
}

pub(crate) struct Shell {
    pub(crate) services: Services,
    pub(crate) jobs: Jobs,
    pub(crate) ui: UiWeak<CompareWindow>,
    /// Told when `Working…` comes and goes.
    on_working: RefCell<Vec<WorkingHook>>,
    working: Cell<bool>,
    armed: Cell<bool>,
    toasts: Cell<i32>,
    me: Weak<Shell>,
}

impl Shell {
    pub(crate) fn new(services: Services, ui: &CompareWindow) -> Rc<Self> {
        Rc::new_cyclic(|me| Self {
            jobs: Jobs::new(services.desktop.clone()),
            services,
            ui: ui.as_weak(),
            on_working: RefCell::default(),
            working: Cell::new(false),
            armed: Cell::new(false),
            toasts: Cell::new(0),
            me: me.clone(),
        })
    }

    pub(crate) fn desktop(&self) -> &dyn Desktop {
        &*self.services.desktop
    }

    /// Runs `work` under the module's guard, if the window is still there.
    pub(crate) fn guarded(me: &Weak<Self>, work: impl FnOnce(&Rc<Self>)) {
        if let Some(shell) = me.upgrade() {
            let context = shell.services.context.clone();
            context.guard(|| work(&shell));
        }
    }

    pub(crate) fn weak(&self) -> Weak<Self> {
        self.me.clone()
    }

    /// Like [`Jobs::submit`], and `Working…` appears if it takes long.
    pub(crate) fn submit<T: Send + 'static>(
        &self,
        slot: Slot,
        work: impl FnOnce(&AtomicBool) -> T + Send + 'static,
        then: impl FnOnce(Result<T, Crashed>) + 'static,
    ) {
        self.jobs.submit(slot, work, then);
        if !self.armed.replace(true) {
            let me = self.weak();
            self.desktop().arm(
                TimerKind::Working,
                WORKING_AFTER,
                Box::new(move || Self::guarded(&me, |shell| shell.set_working(shell.jobs.busy()))),
            );
        }
    }

    /// After results arrived or work was cancelled.
    pub(crate) fn settle(&self) {
        if !self.jobs.busy() {
            self.armed.set(false);
            self.desktop().disarm(TimerKind::Working);
            self.set_working(false);
        }
    }

    pub(crate) fn on_working(&self, told: impl Fn(bool) + 'static) {
        self.on_working.borrow_mut().push(Box::new(told));
    }

    /// `Working…` is up and it is this tab's job.
    pub(crate) fn working(&self, tab: CompareTab) -> bool {
        self.working.get() && self.jobs.busy_on(tab)
    }

    fn set_working(&self, working: bool) {
        if self.working.replace(working) != working {
            for told in self.on_working.borrow().iter() {
                told(working);
            }
        }
    }

    pub(crate) fn notice(&self, text: impl Into<String>) {
        self.services.context.show_notice(text);
    }

    /// The settings button: opens this tool's own page in the TinyToys window.
    pub(crate) fn open_tool_settings(&self) {
        self.services.context.open_settings(ModuleId::CompareFormat);
    }

    pub(crate) fn toast(&self, text: &str) {
        if let Some(ui) = self.ui.upgrade() {
            self.toasts.set(self.toasts.get().wrapping_add(1));
            ui.set_toast(text.into());
            ui.set_toast_serial(self.toasts.get());
        }
    }

    /// Writes one value of `[compare_format]`.
    pub(crate) fn remember(&self, edit: impl FnOnce(&mut CompareFormat) + 'static) {
        self.services
            .context
            .edit_settings(move |settings| edit(&mut settings.compare_format));
    }

    /// Connects a viewer: its view goes to `show`, its copies to the clipboard and its large
    /// indexing to the worker. `install` gives the index back and must not own the viewer.
    pub(crate) fn wire_viewer(
        &self,
        viewer: &Viewer,
        index: u8,
        show: impl Fn(&CompareWindow, ViewerView) + 'static,
        install: impl Fn(Indexed) + 'static,
    ) {
        let ui = self.ui.clone();
        viewer.on_change(move |view| {
            if let Some(ui) = ui.upgrade() {
                show(&ui, view);
            }
        });
        let me = self.weak();
        viewer.on_copy(move |text| Self::guarded(&me, |shell| shell.desktop().copy(text)));
        let me = self.weak();
        let install = Rc::new(install);
        viewer.on_background(move |job| {
            let Some(shell) = me.upgrade() else { return };
            let cancelled = job.cancel_flag();
            let install = install.clone();
            shell.submit(
                Slot::Index(index),
                // the job looks at the viewer's flag itself
                move |_| {
                    (!cancelled.load(Ordering::Relaxed))
                        .then(|| job.run())
                        .flatten()
                },
                move |indexed| {
                    if let Ok(Some(indexed)) = indexed {
                        install(indexed);
                    }
                },
            );
        });
    }
}
