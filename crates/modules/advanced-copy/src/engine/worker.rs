//! The module's one worker thread. Jobs run in order. One paste or copy run is under way at a
//! time; one further direct action can wait for it.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;
use std::time::Duration;

use super::Engine;
use super::desktop::Desktop;

/// How long a stop waits for the run in progress to finish or roll back. Below the 5 seconds
/// Windows gives at session end.
const STOP_WAIT: Duration = Duration::from_secs(4);

type Job<D> = Box<dyn FnOnce(&mut Engine<D>) + Send>;

struct Runs<D: Desktop> {
    busy: bool,
    /// Starts when the run under way ends; a newer one takes its place.
    waiting: Option<Job<D>>,
}

pub(crate) struct Worker<D: Desktop> {
    jobs: mpsc::Sender<Job<D>>,
    stop: Arc<AtomicBool>,
    runs: Arc<Mutex<Runs<D>>>,
    /// Set while an action waits, so that the run under way does not take its time.
    waiting: Arc<AtomicBool>,
    finished: mpsc::Receiver<()>,
}

impl<D: Desktop + 'static> Worker<D> {
    /// `build` makes the engine on the new thread; `stop` is the flag its desktop reads.
    pub(crate) fn start(
        stop: Arc<AtomicBool>,
        build: impl FnOnce() -> Engine<D> + Send + 'static,
    ) -> std::io::Result<Self> {
        let (jobs, queue) = mpsc::channel::<Job<D>>();
        let (done, finished) = mpsc::channel();
        let waiting = Arc::new(AtomicBool::new(false));
        let hurry = waiting.clone();
        thread::Builder::new()
            .name("tt-advanced-copy".into())
            .spawn(move || {
                let mut engine = build();
                engine.hurry = hurry;
                for job in queue {
                    contained(&mut engine, job);
                }
                // the snapshot and the collection go with the engine
                drop(engine);
                let _ = done.send(());
            })?;
        let runs = Runs {
            busy: false,
            waiting: None,
        };
        Ok(Self {
            jobs,
            stop,
            runs: Arc::new(Mutex::new(runs)),
            waiting,
            finished,
        })
    }

    pub(crate) fn post(&self, job: impl FnOnce(&mut Engine<D>) + Send + 'static) {
        if self.jobs.send(Box::new(job)).is_err() {
            tracing::error!("the Advanced Copy worker is gone");
        }
    }

    /// Posts a paste or copy run; false (and nothing happens) while one is under way.
    pub(crate) fn run(&self, job: impl FnOnce(&mut Engine<D>) + Send + 'static) -> bool {
        let mut runs = lock(&self.runs);
        if runs.busy {
            return false;
        }
        runs.busy = true;
        drop(runs);
        self.begin(Box::new(job));
        true
    }

    /// Like [`Self::run`], but while a run is under way the job waits for its end. Only the
    /// newest one waits.
    pub(crate) fn run_or_wait(&self, job: impl FnOnce(&mut Engine<D>) + Send + 'static) {
        let mut runs = lock(&self.runs);
        if runs.busy {
            runs.waiting = Some(Box::new(job));
            self.waiting.store(true, Ordering::SeqCst);
            return;
        }
        runs.busy = true;
        drop(runs);
        self.begin(Box::new(job));
    }

    /// Runs `job`, then whatever came to wait meanwhile.
    fn begin(&self, job: Job<D>) {
        let (runs, waiting, stop) = (self.runs.clone(), self.waiting.clone(), self.stop.clone());
        self.post(move |engine| {
            let mut next = Some(job);
            while let Some(job) = next {
                contained(engine, job);
                let mut runs = lock(&runs);
                waiting.store(false, Ordering::SeqCst);
                // an open popup has the keyboard: what was pressed before is not for it
                next = runs
                    .waiting
                    .take()
                    .filter(|_| !stop.load(Ordering::SeqCst) && !engine.popup_open());
                runs.busy = next.is_some();
            }
        });
    }

    /// Ends the run in progress (finishing or rolling back its restore) and the thread.
    pub(crate) fn stop(self) {
        self.stop.store(true, Ordering::SeqCst);
        drop(self.jobs);
        if self.finished.recv_timeout(STOP_WAIT).is_err() {
            tracing::warn!("the Advanced Copy worker did not finish in time");
        }
    }
}

fn contained<D: Desktop>(engine: &mut Engine<D>, job: Job<D>) {
    if catch_unwind(AssertUnwindSafe(|| job(engine))).is_err() {
        tracing::error!("an Advanced Copy job panicked");
        engine.notice(super::messages::CONVERT_FAILED);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
