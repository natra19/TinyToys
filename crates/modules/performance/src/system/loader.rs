//! The loop of the `performance-system` thread: one section after another, in the order asked.
//! With nothing to load it blocks on its channel.
//!
//! The sources are read on a thread of their own, so that one which hangs is given up on: its
//! section fails, the thread is left to end once the call returns and the next section gets a
//! new one. The threads left behind are counted and limited.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use tt_core::perf::system::{Section, SectionId, SystemError, SystemSource};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    /// How long one section may take.
    pub(crate) patience: Duration,
    /// The most threads left inside a call that does not return.
    pub(crate) most_stuck: usize,
    /// The threads now left behind; one count for every loader of the process.
    pub(crate) stuck: &'static AtomicUsize,
}

#[derive(Clone, Debug)]
pub(crate) struct Load {
    pub(crate) generation: u64,
    pub(crate) sections: Vec<SectionId>,
}

#[derive(Default)]
struct Queue {
    generation: u64,
    sections: VecDeque<SectionId>,
}

impl Queue {
    /// A newer generation replaces what waits; the same one adds to it.
    fn take_in(&mut self, load: Load) {
        if load.generation < self.generation {
            return;
        }
        if load.generation > self.generation {
            self.generation = load.generation;
            self.sections.clear();
        }
        for id in load.sections {
            if !self.sections.contains(&id) {
                self.sections.push_back(id);
            }
        }
    }
}

/// Returns when the channel is disconnected or `stopped` is set. `make` gives the source, on
/// the reading thread, and a new one after a panic.
pub(crate) fn run<S: SystemSource + 'static>(
    make: impl Fn() -> S + Send + Sync + 'static,
    limits: Limits,
    orders: &Receiver<Load>,
    stopped: &AtomicBool,
    mut publish: impl FnMut(u64, SectionId, Result<Section, SystemError>),
) {
    let make = Arc::new(make);
    let mut queue = Queue::default();
    let mut reader = None;
    loop {
        if queue.sections.is_empty() {
            let Ok(load) = orders.recv() else { return };
            queue.take_in(load);
        }
        while let Ok(load) = orders.try_recv() {
            queue.take_in(load);
        }
        if stopped.load(Ordering::SeqCst) {
            return;
        }
        let Some(id) = queue.sections.pop_front() else {
            continue;
        };
        let result = ask(&mut reader, &make, limits, id);
        if stopped.load(Ordering::SeqCst) {
            return;
        }
        if let Err(error) = &result {
            tracing::warn!(section = id.id(), %error, "a System info section was not read");
        }
        publish(queue.generation, id, result);
    }
}

/// The thread that holds the source. Dropping this ends it, at once or when its call returns.
struct Reader {
    ask: Sender<SectionId>,
    answers: Receiver<Result<Section, SystemError>>,
    /// Set by whichever comes first: giving the thread up, or its end.
    parted: Arc<AtomicBool>,
}

impl Reader {
    fn start<S: SystemSource + 'static>(
        make: Arc<impl Fn() -> S + Send + Sync + 'static>,
        stuck: &'static AtomicUsize,
    ) -> std::io::Result<Self> {
        let (ask, asked) = mpsc::channel();
        let (answer, answers) = mpsc::channel();
        let parted = Arc::new(AtomicBool::new(false));
        let ended = parted.clone();
        thread::Builder::new()
            .name("performance-system-read".into())
            .spawn(move || {
                let mut source = None;
                for id in asked {
                    if answer.send(read(&mut source, &*make, id)).is_err() {
                        break;
                    }
                }
                drop(source);
                if ended.swap(true, Ordering::SeqCst) {
                    stuck.fetch_sub(1, Ordering::SeqCst);
                }
            })?;
        Ok(Self {
            ask,
            answers,
            parted,
        })
    }

    fn give_up(self, stuck: &AtomicUsize) {
        stuck.fetch_add(1, Ordering::SeqCst);
        // It may have ended meanwhile.
        if self.parted.swap(true, Ordering::SeqCst) {
            stuck.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

fn ask<S: SystemSource + 'static>(
    reader: &mut Option<Reader>,
    make: &Arc<impl Fn() -> S + Send + Sync + 'static>,
    limits: Limits,
    id: SectionId,
) -> Result<Section, SystemError> {
    let current = match reader.take() {
        Some(current) => current,
        // No further thread is risked until a stuck one has ended.
        None if limits.stuck.load(Ordering::SeqCst) >= limits.most_stuck => {
            return Err(SystemError::TimedOut);
        }
        None => Reader::start(make.clone(), limits.stuck).map_err(|_| SystemError::Unsupported)?,
    };
    current.ask.send(id).map_err(|_| SystemError::Panicked)?;
    match current.answers.recv_timeout(limits.patience) {
        Ok(result) => {
            *reader = Some(current);
            result
        }
        Err(RecvTimeoutError::Timeout) => {
            current.give_up(limits.stuck);
            Err(SystemError::TimedOut)
        }
        Err(RecvTimeoutError::Disconnected) => Err(SystemError::Panicked),
    }
}

fn read<S: SystemSource>(
    source: &mut Option<S>,
    make: &impl Fn() -> S,
    id: SectionId,
) -> Result<Section, SystemError> {
    let answer = catch_unwind(AssertUnwindSafe(|| {
        source.get_or_insert_with(make).load_section(id)
    }));
    match answer {
        Ok(Ok(section)) if section.id() != id => Err(SystemError::Malformed),
        Ok(result) => result,
        Err(_) => {
            // it may be half way through something
            if catch_unwind(AssertUnwindSafe(|| drop(source.take()))).is_err() {
                tracing::error!("a System info source could not be dropped");
            }
            Err(SystemError::Panicked)
        }
    }
}

#[cfg(test)]
mod tests;
