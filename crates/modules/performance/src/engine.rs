//! What the window asks of the worker threads, and what they answer. Nothing here blocks: every
//! answer arrives later on the UI thread as an [`Event`].

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use tt_core::ModuleContext;

use tt_core::perf::system::{Section, SectionId, SystemError};
use tt_core::perf::{
    CoreClasses, Demand, PerfSample, Priority, ProcessDetails, ProcessIdentity, Reading,
};
use tt_win::restart_manager::FileUsersError;
use tt_win::window_at::Picked;

use crate::file_users::Holder;
use crate::rules::Refusal;

mod actions;
mod ending;
mod guard;
mod live;
mod tools;
mod worker;

pub(crate) use actions::Restores;
pub(crate) use guard::{own_pids, system_root};
pub(crate) use live::{Live, Reply, Report};
pub(crate) use worker::Worker;

/// What the window is given when it opens.
pub(crate) struct Services {
    pub(crate) engine: Rc<dyn Engine>,
    pub(crate) context: ModuleContext,
    /// Closes the window; the module destroys it and ends its threads.
    pub(crate) close: Rc<dyn Fn()>,
    /// Shows or hides the corner overlay; the module owns its state.
    pub(crate) toggle_overlay: Rc<dyn Fn()>,
}

/// Tells the answers for one confirmation dialog from those for another.
pub type EndRequest = u64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EndScope {
    /// These processes: one row, or every member of a group.
    Tasks(Vec<ProcessIdentity>),
    /// This process and its descendants, collected again when the user confirms.
    Tree(ProcessIdentity),
}

pub trait Engine {
    /// Replaces the demand. The default demand stops sampling and releases the sources.
    fn watch(&self, demand: Demand, interval: Duration);
    fn sample_now(&self);
    /// Tries the sources that failed again.
    fn retry_failed(&self);
    fn read_details(&self, process: ProcessIdentity);
    fn read_icon(&self, path: PathBuf, size: u32);
    /// Opens and checks the processes, and holds them until [`Engine::confirm_end`] or
    /// [`Engine::cancel_end`]. Nothing is ended yet.
    fn prepare_end(&self, request: EndRequest, scope: EndScope);
    fn confirm_end(&self, request: EndRequest);
    fn cancel_end(&self, request: EndRequest);
    fn set_priority(&self, process: ProcessIdentity, priority: Priority);
    /// Switching off restores the priority seen before switching on.
    fn set_efficiency(&self, process: ProcessIdentity, on: bool);
    fn open_file_location(&self, path: PathBuf);
    fn open_task_manager(&self);
    fn copy(&self, text: String);
    /// Reads these System info sections one after another; each answers with
    /// [`Event::Section`]. A newer generation drops what an older one still waits for.
    fn load_sections(&self, generation: u64, sections: Vec<SectionId>);
    fn open_device_manager(&self);
    /// The setting `vendor_disk_queries`, for the System info reads that follow.
    fn allow_vendor_disks(&self, on: bool);
    /// The P- and E-cores, on a processor that has both. Quick: read once per window.
    fn core_classes(&self) -> Option<CoreClasses> {
        None
    }
    /// Whether Ctrl is down now; `None` if that cannot be told.
    fn control_down(&self) -> Option<bool> {
        None
    }
    /// The window under the pointer.
    fn pick_at_pointer(&self) -> Picked {
        Picked::Nothing
    }
    /// The window in front.
    fn pick_in_front(&self) -> Picked {
        Picked::Nothing
    }
    /// Shows the file picker over `owner`; answers with [`Event::FileChosen`].
    fn choose_file(&self, _owner: isize) {}
    /// Asks who is using the file, on a worker; answers with [`Event::FileUsers`].
    fn file_users(&self, _check: u64, _path: PathBuf) {}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocked {
    /// It exited, or its PID belongs to another process now.
    Gone,
    Refused(Refusal),
    Failed,
}

pub enum Event {
    /// At most one is pending; a newer one replaces it.
    Sample(PerfSample),
    Details(ProcessIdentity, Reading<ProcessDetails>),
    /// `None`: use the generic icon.
    Icon(PathBuf, Option<slint::Image>),
    /// The dialog may be shown: what would be ended, root first, with display names.
    EndReady(EndRequest, Vec<(ProcessIdentity, String)>),
    EndBlocked(EndRequest, Blocked),
    Ended {
        request: EndRequest,
        ended: usize,
        not_ended: usize,
    },
    Changed(ProcessIdentity, Result<(), Blocked>),
    Copied(bool),
    /// The generation it was asked in.
    Section(u64, SectionId, Result<Section, SystemError>),
    /// `Ok(None)`: the user cancelled the picker. `Err`: it could not be shown.
    FileChosen(Result<Option<PathBuf>, ()>),
    /// The check it answers.
    FileUsers(u64, Result<Vec<Holder>, FileUsersError>),
}
