//! The module's side of the history: the recorder as a consumer of the shared sampler, and
//! what the settings page asks.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use tt_core::settings::Performance as Stored;

use super::{Running, Shared, deliver};
use crate::record::STEP;
use crate::record::sample::{Recorder, demand};
use crate::record::service::{Feed, History};
use crate::record::writer::Clock;
use crate::sampler::{Consumer, Order, Sink};
use crate::window::{Archive, HistoryEvent, LiveArchive};

/// Turns the sampler's answers into records and hands them to the writer. Runs on the sampler
/// thread.
fn recorder_sink(feed: Feed, clock: Clock) -> Sink {
    let recorder = RefCell::new(Recorder::default());
    Box::new(move |sample| {
        if let Some(record) = recorder.borrow_mut().take(&sample, clock().wall_ms) {
            feed.record(record);
        }
    })
}

impl Running {
    /// Takes the stored settings and records if they say so.
    pub(super) fn start_history(&self) {
        let run = self.run;
        // a failed or recovered save is shown on the settings page
        self.history.on_health(Some(Arc::new(move || {
            // fails only once the event loop is gone, when nothing is left to show
            drop(slint::invoke_from_event_loop(move || {
                deliver(run, |running| {
                    running.context.refresh_status();
                    running.with_window(|window| window.history_event(HistoryEvent::Health));
                });
            }));
        })));
        self.history.set_dir(self.context.paths().history_dir());
        let stored = self.stored.borrow().clone();
        self.history_settings_changed(&stored);
    }

    /// The history as the window `serial` reads it; answers for another window are dropped.
    pub(super) fn history_archive(&self, run: u64, serial: u64) -> Rc<dyn Archive> {
        let post = Arc::new(move |event| {
            // fails only once the event loop is gone, when nothing is left to show
            drop(slint::invoke_from_event_loop(move || {
                deliver(run, |running| running.history_event(serial, event));
            }));
        });
        Rc::new(LiveArchive::new(self.history.clone(), post))
    }

    fn history_event(&self, serial: u64, event: HistoryEvent) {
        if serial == self.opened.get() {
            self.with_window(|window| window.history_event(event));
        }
    }

    pub(super) fn history_settings_changed(&self, settings: &Stored) {
        self.history
            .set_keep_days(u8::from(settings.history_days).into());
        if settings.record_history == self.history.recording() {
            return;
        }
        if !settings.record_history {
            // the sampler first, so that nothing follows the writer's stop
            self.hub.leave(Consumer::Recorder);
            self.history.stop();
        } else if let Err(error) = self.record() {
            tracing::warn!(kind = ?error.kind(), "history not recorded");
            self.hub.leave(Consumer::Recorder);
            self.history.stop();
        }
        self.context.refresh_status();
    }

    fn record(&self) -> std::io::Result<()> {
        let feed = self.history.start()?;
        self.hub.join(
            Consumer::Recorder,
            recorder_sink(feed, self.history.clock()),
        )?;
        self.hub
            .send(Order::Watch(Consumer::Recorder, demand(), STEP));
        Ok(())
    }

    /// Writes what is pending before it returns, unless the disk does not answer: Windows may
    /// end the process right after.
    pub(super) fn stop_history(&self) {
        self.history.on_health(None);
        if self.history.recording() {
            self.hub.leave(Consumer::Recorder);
            self.history.stop_and_wait();
        }
    }
}

impl Shared {
    /// The history, for the settings page and the History view.
    pub(crate) fn history(&self) -> &History {
        &self.history
    }

    /// Where the history is, for a page shown while the tool was never started.
    pub fn set_history_dir(&self, dir: std::path::PathBuf) {
        self.history.set_dir(dir);
    }

    /// Whether the last write failed: the page then says
    /// `Couldn't save the history. Check the free space on your disk.`
    pub fn history_save_failed(&self) -> bool {
        self.history.save_failed()
    }

    /// The bytes the history takes, answered on another thread.
    pub fn history_size(&self, reply: impl FnOnce(u64) + Send + 'static) {
        self.history().size(Box::new(reply));
    }

    /// Deletes the history. `false`: some files could not be deleted. Answered on another
    /// thread.
    pub fn clear_history(&self, reply: impl FnOnce(bool) + Send + 'static) {
        self.history().clear(Box::new(reply));
    }
}
