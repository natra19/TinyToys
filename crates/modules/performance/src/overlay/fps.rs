//! The frame capture behind the overlay's FPS metrics: which process is captured, when
//! PresentMon runs and what its frames say. Windows and the clock are behind [`Host`] and
//! [`Capturer`]; starting and stopping happen on a thread of their own, because a stop can
//! take seconds. Nothing polls: there is one one-shot timer.

mod meter;
mod windows;
mod worker;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tt_core::perf::fps::{FpsReading, TargetRule};
use tt_win::fps_capture::{CaptureError, CaptureEvent};

use self::meter::{Meter, lock};
pub(crate) use self::windows::{PresentMon, WindowsHost};
use self::worker::{Command, Worker};

/// The overlay's rhythm.
const TICK: Duration = Duration::from_secs(1);

/// What the capture says; the settings page shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CaptureReport {
    /// Nothing is wanted: hidden, no FPS metric or no access.
    #[default]
    Idle,
    NoGame,
    Capturing,
    StartFailed,
    Stopped,
    /// Windows refused the trace.
    Denied,
}

/// The UI thread's side of the outside world.
pub(crate) trait Host {
    fn now(&self) -> Instant;
    /// The file name of the process, empty if it is gone. It is not opened.
    fn image_name(&mut self, pid: u32) -> String;
    /// One call of [`Runtime::update`] after this long; replaces the one before.
    fn wake_after(&mut self, after: Option<Duration>);
}

pub(crate) type OnEvent = Box<dyn FnMut(CaptureEvent) + Send>;

/// Starts captures, on the capture thread. Dropping what it returns stops the capture.
pub(crate) trait Capturer: Send {
    /// Ends what a killed run of the app left behind, where that is possible.
    fn clean_up(&mut self) {}
    fn start(&mut self, pid: u32, on_event: OnEvent) -> Result<Box<dyn Send>, CaptureError>;
}

/// Called from other threads when [`Runtime::update`] has something to do.
pub(crate) type Notify = Arc<dyn Fn() + Send + Sync>;

/// Why a game is not captured again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    StartFailed,
    Stopped,
    Denied,
    /// Its process has exited.
    Gone,
}

#[derive(Clone, Copy, Debug)]
struct Game {
    pid: u32,
    running: bool,
    restarted: bool,
    end: Option<End>,
}

impl Game {
    fn new(pid: u32) -> Self {
        Self {
            pid,
            running: false,
            restarted: false,
            end: None,
        }
    }
}

pub(crate) struct Runtime {
    host: Box<dyn Host>,
    report: Box<dyn FnMut(CaptureReport)>,
    worker: Worker,
    meter: Arc<Mutex<Meter>>,
    rule: TargetRule,
    /// The process in front, also while inactive.
    front: Option<u32>,
    /// The last name asked for: moving a window reports the same process again and again.
    named: Option<(u32, String)>,
    active: bool,
    game: Option<Game>,
    reading: FpsReading,
    reported: CaptureReport,
}

impl Runtime {
    pub(crate) fn new(
        host: Box<dyn Host>,
        capturer: Box<dyn Capturer>,
        notify: Notify,
        report: Box<dyn FnMut(CaptureReport)>,
    ) -> Self {
        let meter = Arc::<Mutex<Meter>>::default();
        Self {
            host,
            report,
            worker: Worker::new(capturer, meter.clone(), notify),
            meter,
            rule: TargetRule::default(),
            front: None,
            named: None,
            active: false,
            game: None,
            reading: FpsReading::default(),
            reported: CaptureReport::Idle,
        }
    }

    /// Once, when the module starts.
    pub(crate) fn clean_up(&mut self) {
        self.worker.send(Command::CleanUp);
    }

    /// The values as of the last update; all `None` without a game.
    pub(crate) fn reading(&self) -> FpsReading {
        self.reading
    }

    pub(crate) fn foreground(&mut self, pid: u32) {
        self.front = Some(pid);
        if self.active {
            self.feed(pid);
            self.update();
        }
    }

    /// Whether frames are wanted: the overlay is drawn with an FPS metric and access is there.
    pub(crate) fn set_active(&mut self, active: bool) {
        if self.active == active {
            return;
        }
        self.active = active;
        if active && let Some(pid) = self.front {
            // at once, and not the target from before: that one may be gone
            let name = self.name(pid);
            let now = self.host.now();
            self.rule.take(pid, &name, now);
        }
        self.update();
    }

    fn feed(&mut self, pid: u32) {
        let name = self.name(pid);
        let now = self.host.now();
        self.rule.foreground(pid, &name, now);
    }

    fn name(&mut self, pid: u32) -> String {
        if self.named.as_ref().is_none_or(|(named, _)| *named != pid) {
            self.named = Some((pid, self.host.image_name(pid)));
        }
        self.named
            .as_ref()
            .map(|(_, name)| name.clone())
            .unwrap_or_default()
    }

    /// Brings the capture, the values and the timer up to date.
    pub(crate) fn update(&mut self) {
        if !self.active {
            self.stop();
            // access may be back: a refusal is worth another try then
            if let Some(game) = &mut self.game
                && game.end == Some(End::Denied)
            {
                game.end = None;
            }
            self.reading = FpsReading::default();
            self.host.wake_after(None);
            self.tell(CaptureReport::Idle);
            return;
        }
        let now = self.host.now();
        let target = self.rule.target(now);
        if target != self.game.map(|game| game.pid) {
            self.stop();
            self.game = target.map(Game::new);
        }
        let failure = lock(&self.meter).failure.take();
        if let Some(error) = failure {
            self.failed(error);
        }
        self.start();
        let status = self.measure(now);
        let switch = self.rule.switches_at();
        let switch = switch.map(|at| at.saturating_duration_since(now));
        let tick = self.game.is_some_and(|game| game.running).then_some(TICK);
        self.host.wake_after(switch.into_iter().chain(tick).min());
        self.tell(status);
    }

    fn start(&mut self) {
        let Some(game) = &mut self.game else {
            return;
        };
        if game.running || game.end.is_some() {
            return;
        }
        game.running = true;
        let generation = lock(&self.meter).reset();
        self.worker.send(Command::Start {
            pid: game.pid,
            generation,
        });
    }

    fn stop(&mut self) {
        let Some(game) = &mut self.game else {
            return;
        };
        if std::mem::take(&mut game.running) {
            // what the old capture still sends is dropped
            lock(&self.meter).reset();
            self.worker.send(Command::Stop);
        }
    }

    /// A capture ended by itself or did not start: one restart per game.
    fn failed(&mut self, error: CaptureError) {
        self.stop();
        let Some(mut game) = self.game else {
            return;
        };
        game.end = match error {
            CaptureError::AccessDenied => Some(End::Denied),
            _ if self.host.image_name(game.pid).is_empty() => Some(End::Gone),
            CaptureError::Start if !game.restarted => Some(End::StartFailed),
            CaptureError::Ended if !game.restarted => None,
            CaptureError::Start | CaptureError::Ended => Some(End::Stopped),
        };
        game.restarted = true;
        self.game = Some(game);
    }

    fn measure(&mut self, now: Instant) -> CaptureReport {
        self.reading = FpsReading::default();
        let Some(game) = self.game else {
            return CaptureReport::NoGame;
        };
        match game.end {
            Some(End::StartFailed) => return CaptureReport::StartFailed,
            Some(End::Stopped) => return CaptureReport::Stopped,
            Some(End::Denied) => return CaptureReport::Denied,
            Some(End::Gone) => return CaptureReport::NoGame,
            None => {}
        }
        let mut meter = lock(&self.meter);
        // seen at the tick, so "no game" may take a tick longer than the rule says
        if meter.take_new() {
            self.rule.frame(now);
        }
        if !self.rule.has_game(now) {
            return CaptureReport::NoGame;
        }
        self.reading = meter.reading();
        CaptureReport::Capturing
    }

    fn tell(&mut self, status: CaptureReport) {
        if self.reported != status {
            self.reported = status;
            (self.report)(status);
        }
    }

    /// Ends the capture and waits for it, so that no trace session outlives the app.
    pub(crate) fn shutdown(&mut self) {
        self.set_active(false);
        self.worker.shutdown();
    }
}

#[cfg(test)]
mod tests;
