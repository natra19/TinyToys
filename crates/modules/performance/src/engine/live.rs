//! The real [`Engine`]: the sampler thread and the actions thread of one window. Dropping or
//! shutting it down ends both, so a closed window leaves no process data and no handle.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use tt_core::perf::system::{Section, SectionId, SystemError};
use tt_core::perf::{
    CoreClasses, Demand, PerfSample, Priority, ProcessDetails, ProcessIdentity, Reading,
};
use tt_win::process::Icon;
use tt_win::restart_manager::FileUsersError;
use tt_win::window_at::{self, Picked};

use super::actions::{Actions, Command, Restores};
use super::guard::Guard;
use super::tools::FileTools;
use super::worker::Worker;
use super::{Blocked, EndRequest, EndScope, Engine, Event};
use crate::demand::Mailbox;
use crate::file_users::Holder;
use crate::sampler::{Consumer, Hub, Order};
use crate::system::loader::{self, Limits, Load};
use crate::system::source;

static STUCK_READERS: AtomicUsize = AtomicUsize::new(0);
const SYSTEM_LIMITS: Limits = Limits {
    patience: Duration::from_secs(15),
    most_stuck: 3,
    stuck: &STUCK_READERS,
};

/// What a thread tells the UI thread: an [`Event`] without the parts that cannot leave it.
pub(crate) enum Reply {
    /// A sample waits in the mailbox.
    Sample,
    Details(ProcessIdentity, Reading<ProcessDetails>),
    Icon(PathBuf, Option<Icon>),
    EndReady(EndRequest, Vec<(ProcessIdentity, String)>),
    EndBlocked(EndRequest, Blocked),
    Ended {
        request: EndRequest,
        ended: usize,
        not_ended: usize,
    },
    Changed(ProcessIdentity, Result<(), Blocked>),
    Copied(bool),
    Section(u64, SectionId, Result<Section, SystemError>),
    FileChosen(Result<Option<PathBuf>, ()>),
    FileUsers(u64, Result<Vec<Holder>, FileUsersError>),
}

/// The kind and the numbers only: replies hold names, paths and command lines.
impl std::fmt::Debug for Reply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sample => f.write_str("Sample"),
            Self::Details(process, _) => write!(f, "Details({})", process.pid),
            Self::Icon(..) => f.write_str("Icon"),
            Self::EndReady(request, listed) => {
                write!(f, "EndReady({request}, {} processes)", listed.len())
            }
            Self::EndBlocked(request, reason) => write!(f, "EndBlocked({request}, {reason:?})"),
            Self::Ended {
                request,
                ended,
                not_ended,
            } => write!(f, "Ended({request}, {ended}, {not_ended})"),
            Self::Changed(process, result) => write!(f, "Changed({}, {result:?})", process.pid),
            Self::Copied(written) => write!(f, "Copied({written})"),
            Self::Section(generation, id, result) => {
                write!(f, "Section({generation}, {}, {})", id.id(), result.is_ok())
            }
            Self::FileChosen(chosen) => write!(f, "FileChosen({})", chosen.is_ok()),
            Self::FileUsers(check, result) => {
                write!(f, "FileUsers({check}, {})", result.is_ok())
            }
        }
    }
}

/// Called on the worker threads.
pub(crate) type Report = Arc<dyn Fn(Reply) + Send + Sync>;

pub(crate) struct Live {
    /// The sampler, shared with the overlay.
    hub: Rc<Hub>,
    actions: Worker<Command>,
    samples: Arc<Mailbox<PerfSample>>,
    /// Started with the first load.
    system: RefCell<Option<Worker<Load>>>,
    /// Shared with the System info readers.
    vendor_disks: Arc<AtomicBool>,
    report: Report,
    files: FileTools,
    closed: Cell<bool>,
}

impl Live {
    pub(crate) fn start(report: Report, restores: Restores, hub: Rc<Hub>) -> std::io::Result<Self> {
        let samples = Arc::new(Mailbox::default());
        let mailbox = samples.clone();
        let told = report.clone();
        let system_report = report.clone();
        let actions = Worker::start("performance-actions", move |commands, stopped| {
            Actions::new(
                Guard::new(tt_win::process::own_image_path()),
                restores,
                report,
            )
            .run(commands, stopped);
        })?;
        hub.join(
            Consumer::Window,
            Box::new(move |sample| {
                if mailbox.put(sample) {
                    told(Reply::Sample);
                }
            }),
        )?;
        Ok(Self {
            hub,
            actions,
            samples,
            system: RefCell::new(None),
            vendor_disks: Arc::default(),
            files: FileTools::new(system_report.clone()),
            report: system_report,
            closed: Cell::new(false),
        })
    }

    fn start_system(&self) -> std::io::Result<Worker<Load>> {
        let report = self.report.clone();
        let vendor_disks = self.vendor_disks.clone();
        Worker::start("performance-system", move |orders, stopped| {
            loader::run(
                move || source::Windows::new(vendor_disks.clone()),
                SYSTEM_LIMITS,
                &orders,
                stopped,
                |generation, id, result| report(Reply::Section(generation, id, result)),
            );
        })
    }

    /// No thread does anything more; what is under way ends by itself.
    pub(crate) fn shutdown(&self) {
        self.leave();
        self.actions.stop();
        self.files.stop();
        if let Some(system) = self.system.borrow().as_ref() {
            system.stop();
        }
        self.samples.take();
    }

    fn leave(&self) {
        if !self.closed.replace(true) {
            self.hub.leave(Consumer::Window);
        }
    }

    /// Nothing after the window is gone: the sampler may live on for the overlay.
    fn order(&self, order: Order) {
        if !self.closed.get() {
            self.hub.send(order);
        }
    }

    /// On the UI thread: the event for the window.
    pub(crate) fn event(&self, reply: Reply) -> Option<Event> {
        Some(match reply {
            Reply::Sample => Event::Sample(self.samples.take()?),
            Reply::Details(process, details) => Event::Details(process, details),
            Reply::Icon(path, icon) => Event::Icon(path, icon.map(image)),
            Reply::EndReady(request, listed) => Event::EndReady(request, listed),
            Reply::EndBlocked(request, reason) => Event::EndBlocked(request, reason),
            Reply::Ended {
                request,
                ended,
                not_ended,
            } => Event::Ended {
                request,
                ended,
                not_ended,
            },
            Reply::Changed(process, result) => Event::Changed(process, result),
            Reply::Copied(written) => Event::Copied(written),
            Reply::Section(generation, id, result) => Event::Section(generation, id, result),
            Reply::FileChosen(chosen) => {
                self.files.chosen();
                Event::FileChosen(chosen)
            }
            Reply::FileUsers(check, result) => Event::FileUsers(check, result),
        })
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.leave();
    }
}

fn image(icon: Icon) -> slint::Image {
    let buffer = slint::SharedPixelBuffer::clone_from_slice(&icon.rgba, icon.width, icon.height);
    slint::Image::from_rgba8(buffer)
}

impl Engine for Live {
    fn watch(&self, demand: Demand, interval: Duration) {
        self.order(Order::Watch(Consumer::Window, demand, interval));
    }

    fn sample_now(&self) {
        self.order(Order::SampleNow(Consumer::Window));
    }

    fn retry_failed(&self) {
        self.order(Order::Retry(Consumer::Window));
    }

    fn read_details(&self, process: ProcessIdentity) {
        self.actions.send(Command::Details(process));
    }

    fn read_icon(&self, path: PathBuf, size: u32) {
        self.actions.send(Command::Icon(path, size));
    }

    fn prepare_end(&self, request: EndRequest, scope: EndScope) {
        self.actions.send(Command::Prepare(request, scope));
    }

    fn confirm_end(&self, request: EndRequest) {
        self.actions.send(Command::Confirm(request));
    }

    fn cancel_end(&self, request: EndRequest) {
        self.actions.send(Command::Cancel(request));
    }

    fn set_priority(&self, process: ProcessIdentity, priority: Priority) {
        self.actions.send(Command::Priority(process, priority));
    }

    fn set_efficiency(&self, process: ProcessIdentity, on: bool) {
        self.actions.send(Command::Efficiency(process, on));
    }

    fn open_file_location(&self, path: PathBuf) {
        self.actions.send(Command::Reveal(path));
    }

    fn open_task_manager(&self) {
        self.actions.send(Command::TaskManager);
    }

    fn copy(&self, text: String) {
        self.actions.send(Command::Copy(text));
    }

    fn load_sections(&self, generation: u64, sections: Vec<SectionId>) {
        if self.closed.get() {
            return;
        }
        let mut system = self.system.borrow_mut();
        if system.is_none() {
            match self.start_system() {
                Ok(worker) => *system = Some(worker),
                Err(error) => {
                    tracing::error!(%error, "System info thread not started");
                    for id in sections {
                        let failed = Err(SystemError::Unsupported);
                        (self.report)(Reply::Section(generation, id, failed));
                    }
                    return;
                }
            }
        }
        if let Some(system) = system.as_ref() {
            system.send(Load {
                generation,
                sections,
            });
        }
    }

    fn open_device_manager(&self) {
        self.actions.send(Command::DeviceManager);
    }

    fn allow_vendor_disks(&self, on: bool) {
        self.vendor_disks.store(on, Ordering::SeqCst);
    }

    fn core_classes(&self) -> Option<CoreClasses> {
        tt_win::perf::core_classes()
    }

    fn control_down(&self) -> Option<bool> {
        Some(tt_win::input::held_modifiers().ctrl)
    }

    fn pick_at_pointer(&self) -> Picked {
        window_at::cursor_position().map_or(Picked::Nothing, |(x, y)| window_at::window_at(x, y))
    }

    fn pick_in_front(&self) -> Picked {
        window_at::foreground_window()
    }

    fn choose_file(&self, owner: isize) {
        if !self.closed.get() {
            self.files.choose(owner);
        }
    }

    fn file_users(&self, check: u64, path: PathBuf) {
        if !self.closed.get() {
            self.files.check(check, path);
        }
    }
}

#[cfg(test)]
mod tests;
