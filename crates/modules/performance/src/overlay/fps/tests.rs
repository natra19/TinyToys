//! The capture runtime with a fake clock, fake processes and a fake capturer.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};

use tt_core::perf::fps::FpsAccess;
use tt_core::settings::Overlay;
use tt_win::fps_capture::Frame;

use super::*;
use crate::overlay::Metric;
use crate::overlay::fake::{Log, Window, source};
use crate::overlay::metrics::Access;
use crate::overlay::runtime::Controller;
use crate::sampler::{Hub, Sink};

const WAIT: Duration = Duration::from_secs(10);
const GAME: u32 = 10;
const OTHER: u32 = 20;
const SHELL: u32 = 30;

enum Call {
    CleanUp,
    Start(u32, OnEvent),
    Stop(u32),
}

struct Clock {
    now: Instant,
    wake: Option<Duration>,
    gone: Vec<u32>,
}

struct FakeHost(Rc<RefCell<Clock>>);

impl Host for FakeHost {
    fn now(&self) -> Instant {
        self.0.borrow().now
    }

    fn image_name(&mut self, pid: u32) -> String {
        match pid {
            _ if self.0.borrow().gone.contains(&pid) => String::new(),
            SHELL => "explorer.exe".to_owned(),
            _ => "game.exe".to_owned(),
        }
    }

    fn wake_after(&mut self, after: Option<Duration>) {
        self.0.borrow_mut().wake = after;
    }
}

struct Handle {
    pid: u32,
    calls: Sender<Call>,
    /// A stop that takes until the test says so.
    slow: Option<Receiver<()>>,
}

impl Drop for Handle {
    fn drop(&mut self) {
        if let Some(slow) = self.slow.take() {
            let _ = slow.recv_timeout(WAIT);
        }
        let _ = self.calls.send(Call::Stop(self.pid));
    }
}

struct FakeCapturer {
    calls: Sender<Call>,
    slow: Option<Receiver<()>>,
    refuses: bool,
}

impl Capturer for FakeCapturer {
    fn clean_up(&mut self) {
        let _ = self.calls.send(Call::CleanUp);
    }

    fn start(&mut self, pid: u32, on_event: OnEvent) -> Result<Box<dyn Send>, CaptureError> {
        let _ = self.calls.send(Call::Start(pid, on_event));
        if self.refuses {
            return Err(CaptureError::Start);
        }
        Ok(Box::new(Handle {
            pid,
            calls: self.calls.clone(),
            slow: self.slow.take(),
        }))
    }
}

struct Rig {
    runtime: Runtime,
    clock: Rc<RefCell<Clock>>,
    calls: Receiver<Call>,
    notified: Receiver<()>,
    reports: Rc<RefCell<Vec<CaptureReport>>>,
    /// Of the capture started last.
    events: Option<OnEvent>,
}

fn rig_with(slow: Option<Receiver<()>>, refuses: bool) -> Rig {
    let clock = Rc::new(RefCell::new(Clock {
        now: Instant::now(),
        wake: None,
        gone: Vec::new(),
    }));
    let (calls, received) = mpsc::channel();
    let (poke, notified) = mpsc::channel();
    let poke = Mutex::new(poke);
    let reports = Rc::<RefCell<Vec<CaptureReport>>>::default();
    let log = reports.clone();
    let runtime = Runtime::new(
        Box::new(FakeHost(clock.clone())),
        Box::new(FakeCapturer {
            calls,
            slow,
            refuses,
        }),
        Arc::new(move || {
            let _ = poke.lock().map(|poke| poke.send(()));
        }),
        Box::new(move |report| log.borrow_mut().push(report)),
    );
    Rig {
        runtime,
        clock,
        calls: received,
        notified,
        reports,
        events: None,
    }
}

fn rig() -> Rig {
    rig_with(None, false)
}

impl Rig {
    /// Time passes and the timer fires.
    fn wait(&mut self, ms: u64) {
        self.clock.borrow_mut().now += Duration::from_millis(ms);
        self.runtime.update();
    }

    fn started(&mut self) -> u32 {
        match self.calls.recv_timeout(WAIT) {
            Ok(Call::Start(pid, events)) => {
                self.events = Some(events);
                pid
            }
            _ => panic!("expected a start"),
        }
    }

    fn stopped(&mut self) -> u32 {
        match self.calls.recv_timeout(WAIT) {
            Ok(Call::Stop(pid)) => pid,
            _ => panic!("expected a stop"),
        }
    }

    fn nothing_more(&mut self) {
        let next = self.calls.recv_timeout(Duration::from_millis(100));
        assert!(next.is_err(), "another call");
    }

    /// Shown, with the game in front for 2 s.
    fn playing(&mut self) {
        self.runtime.set_active(true);
        self.runtime.foreground(GAME);
        self.wait(2000);
        assert_eq!(self.started(), GAME);
    }

    /// `count` frames of `ms` each on `chain`, ending at `end_ms` of the capture.
    fn frames(&mut self, chain: u64, count: u64, ms: u64, end_ms: u64) {
        let events = self.events.as_mut().expect("a capture");
        for i in (0..count).rev() {
            events(CaptureEvent::Frame(Frame {
                at: Duration::from_millis(end_ms - i * ms),
                interval_ms: ms as f64,
                swap_chain: chain,
            }));
        }
    }

    /// The capture ends by itself and the UI thread hears of it.
    fn ends(&mut self, error: CaptureError) {
        let events = self.events.as_mut().expect("a capture");
        events(CaptureEvent::Stopped(error));
        self.notified.recv_timeout(WAIT).expect("a notice");
        self.runtime.update();
    }

    fn status(&self) -> CaptureReport {
        self.reports.borrow().last().copied().unwrap_or_default()
    }

    fn wake(&self) -> Option<Duration> {
        self.clock.borrow().wake
    }
}

#[test]
fn inactive_it_starts_nothing_and_sets_no_timer() {
    let mut rig = rig();
    rig.runtime.foreground(GAME);
    rig.wait(5000);
    assert_eq!(rig.wake(), None);
    assert_eq!(rig.status(), CaptureReport::Idle);
    rig.nothing_more();
}

#[test]
fn a_target_is_captured_after_2_seconds_and_shows_values() {
    let mut rig = rig();
    rig.runtime.set_active(true);
    rig.runtime.foreground(GAME);
    assert_eq!(rig.wake(), Some(Duration::from_secs(2)));
    assert_eq!(rig.status(), CaptureReport::NoGame);
    rig.wait(2000);
    assert_eq!(rig.started(), GAME);
    assert_eq!(rig.wake(), Some(TICK));
    assert_eq!(rig.runtime.reading(), FpsReading::default());

    rig.frames(1, 120, 10, 3000);
    rig.wait(1000);
    assert_eq!(rig.status(), CaptureReport::Capturing);
    let reading = rig.runtime.reading();
    assert_eq!(reading.fps, Some(100.0));
    assert_eq!(reading.frame_ms, Some(10.0));
    assert_eq!(reading.low1, Some(100.0));

    rig.wait(2000);
    assert_eq!(rig.status(), CaptureReport::NoGame);
    assert_eq!(rig.runtime.reading(), FpsReading::default());
}

#[test]
fn the_swap_chain_with_the_most_presents_is_read() {
    let mut rig = rig();
    rig.playing();
    rig.frames(7, 20, 50, 2000);
    rig.frames(1, 100, 10, 2000);
    rig.wait(1000);
    assert_eq!(rig.runtime.reading().fps, Some(100.0));
}

#[test]
fn an_ignored_process_is_no_target() {
    let mut rig = rig();
    rig.runtime.set_active(true);
    rig.runtime.foreground(SHELL);
    rig.wait(5000);
    assert_eq!(rig.status(), CaptureReport::NoGame);
    assert_eq!(rig.wake(), None);
    rig.nothing_more();
}

#[test]
fn another_game_takes_over_after_2_seconds_with_clean_statistics() {
    let mut rig = rig();
    rig.playing();
    rig.frames(1, 100, 10, 2000);
    rig.wait(500);
    rig.runtime.foreground(OTHER);
    rig.wait(1999);
    rig.nothing_more();
    rig.wait(1);
    assert_eq!(rig.stopped(), GAME);
    assert_eq!(rig.started(), OTHER);
    assert_eq!(rig.runtime.reading(), FpsReading::default());
    assert_eq!(rig.status(), CaptureReport::NoGame);
}

#[test]
fn a_capture_that_ends_is_restarted_once() {
    let mut rig = rig();
    rig.playing();
    rig.ends(CaptureError::Ended);
    assert_eq!((rig.stopped(), rig.started()), (GAME, GAME));
    rig.ends(CaptureError::Ended);
    assert_eq!(rig.stopped(), GAME);
    assert_eq!(rig.status(), CaptureReport::Stopped);
    rig.wait(5000);
    rig.nothing_more();
    assert_eq!(rig.wake(), None);
    // another game has its own restart
    rig.runtime.foreground(OTHER);
    rig.wait(2000);
    assert_eq!(rig.started(), OTHER);
}

#[test]
fn a_game_that_exited_is_not_captured_again() {
    let mut rig = rig();
    rig.playing();
    rig.clock.borrow_mut().gone.push(GAME);
    rig.ends(CaptureError::Ended);
    assert_eq!(rig.stopped(), GAME);
    assert_eq!(rig.status(), CaptureReport::NoGame);
    rig.nothing_more();
}

#[test]
fn a_capture_that_cannot_start_is_reported_and_not_repeated() {
    let mut rig = rig_with(None, true);
    rig.playing();
    rig.notified.recv_timeout(WAIT).expect("a notice");
    rig.runtime.update();
    assert_eq!(rig.status(), CaptureReport::StartFailed);
    rig.wait(5000);
    rig.nothing_more();
}

#[test]
fn a_refused_trace_is_denied_and_tried_again_only_after_a_pause() {
    let mut rig = rig();
    rig.playing();
    rig.ends(CaptureError::AccessDenied);
    assert_eq!(rig.stopped(), GAME);
    assert_eq!(rig.status(), CaptureReport::Denied);
    rig.wait(5000);
    rig.nothing_more();
    rig.runtime.set_active(false);
    rig.runtime.set_active(true);
    assert_eq!(rig.started(), GAME);
}

#[test]
fn hiding_returns_at_once_while_the_stop_is_slow() {
    let (release, slow) = mpsc::channel();
    let mut rig = rig_with(Some(slow), false);
    rig.playing();
    let hidden = Instant::now();
    rig.runtime.set_active(false);
    assert!(hidden.elapsed() < Duration::from_secs(2));
    assert_eq!((rig.status(), rig.wake()), (CaptureReport::Idle, None));
    rig.nothing_more();
    release.send(()).expect("the capture thread");
    assert_eq!(rig.stopped(), GAME);
}

#[test]
fn a_quick_hide_and_show_stops_before_it_starts_again() {
    let (release, slow) = mpsc::channel();
    let mut rig = rig_with(Some(slow), false);
    rig.playing();
    for _ in 0..3 {
        rig.runtime.set_active(false);
        rig.runtime.set_active(true);
    }
    rig.nothing_more();
    release.send(()).expect("the capture thread");
    // the starts that were overtaken are left out
    assert_eq!(rig.stopped(), GAME);
    assert_eq!(rig.started(), GAME);
    rig.nothing_more();
}

#[test]
fn frames_of_a_stopped_capture_are_dropped() {
    let mut rig = rig();
    rig.playing();
    let mut old = rig.events.take().expect("a capture");
    rig.runtime.set_active(false);
    rig.runtime.set_active(true);
    assert_eq!((rig.stopped(), rig.started()), (GAME, GAME));
    old(CaptureEvent::Frame(Frame {
        at: Duration::from_secs(1),
        interval_ms: 10.0,
        swap_chain: 1,
    }));
    rig.wait(1000);
    assert_eq!(rig.status(), CaptureReport::NoGame);
}

#[test]
fn shutdown_waits_for_the_capture_to_stop() {
    let mut rig = rig();
    rig.playing();
    rig.runtime.shutdown();
    assert!(matches!(rig.calls.try_recv(), Ok(Call::Stop(GAME))));
}

fn overlay_with(metrics: &[&str], runtime: Runtime) -> (Controller, Rc<RefCell<Log>>) {
    let settings = Overlay {
        metrics: metrics.iter().map(|&id| id.to_owned()).collect(),
        ..Overlay::default()
    };
    let hub = Rc::new(Hub::new(source().0));
    let sink = Box::new(|| -> Sink { Box::new(|_| {}) });
    let mut overlay = Controller::new(hub, settings, Rc::default(), sink);
    overlay.set_fps(runtime);
    let log = Rc::<RefCell<Log>>::default();
    log.borrow_mut().front.pid = GAME;
    overlay
        .turn_on(Box::new(Window(log.clone())))
        .expect("shown");
    (overlay, log)
}

fn line(log: &Rc<RefCell<Log>>) -> String {
    let log = log.borrow();
    log.shown.last().expect("drawn").accessible.clone()
}

#[test]
fn the_overlay_draws_the_values_of_the_capture() {
    let Rig {
        runtime,
        clock,
        calls,
        ..
    } = rig();
    let (mut overlay, log) = overlay_with(&["fps", "frametime", "low1"], runtime);
    assert_eq!(line(&log), "FPS n/a, Frame time n/a, 1% low n/a");
    overlay
        .set_fps_access(access(FpsAccess::Active, true))
        .expect("drawn");
    clock.borrow_mut().now += Duration::from_secs(2);
    overlay.fps_wake().expect("drawn");
    let Ok(Call::Start(GAME, mut events)) = calls.recv_timeout(WAIT) else {
        panic!("expected a start");
    };
    for i in 0..100 {
        events(CaptureEvent::Frame(Frame {
            at: Duration::from_millis(i * 8),
            interval_ms: 8.0,
            swap_chain: 1,
        }));
    }
    clock.borrow_mut().now += TICK;
    overlay.fps_wake().expect("drawn");
    assert_eq!(line(&log), "FPS 100, Frame time 8.0 ms, 1% low 125");

    overlay
        .set_fps_access(access(FpsAccess::Off, false))
        .expect("drawn");
    assert_eq!(line(&log), "No data");
    assert!(overlay.unavailable(Metric::Fps).is_some());
    assert!(matches!(calls.recv_timeout(WAIT), Ok(Call::Stop(GAME))));
}

#[test]
fn without_an_fps_metric_nothing_is_captured() {
    let Rig {
        runtime,
        clock,
        calls,
        ..
    } = rig();
    let (mut overlay, _log) = overlay_with(&["cpu"], runtime);
    overlay
        .set_fps_access(access(FpsAccess::AlreadyHad, true))
        .expect("drawn");
    clock.borrow_mut().now += Duration::from_secs(5);
    overlay.fps_wake().expect("drawn");
    assert_eq!(clock.borrow().wake, None);
    assert!(calls.recv_timeout(Duration::from_millis(100)).is_err());
    overlay.turn_off();
}

#[test]
fn the_cleanup_runs_on_the_capture_thread_before_any_start() {
    let mut rig = rig();
    rig.runtime.clean_up();
    assert!(matches!(rig.calls.recv_timeout(WAIT), Ok(Call::CleanUp)));
    rig.playing();
}

fn access(state: FpsAccess, usable: bool) -> Access {
    Access {
        state: Some(state),
        usable,
        unread: false,
    }
}

#[test]
fn a_refused_removal_does_not_stop_the_capture() {
    let Rig { runtime, calls, .. } = rig();
    let (mut overlay, _log) = overlay_with(&["fps"], runtime);
    overlay
        .set_fps_access(access(FpsAccess::Active, true))
        .expect("drawn");
    let Ok(Call::Start(GAME, _events)) = calls.recv_timeout(WAIT) else {
        panic!("expected a start");
    };
    overlay
        .set_fps_access(access(FpsAccess::Refused, true))
        .expect("drawn");
    assert_eq!(overlay.unavailable(Metric::Fps), None);
    assert!(calls.recv_timeout(Duration::from_millis(100)).is_err());
}

#[test]
fn shown_again_it_takes_what_is_in_front_and_not_the_old_target() {
    let mut rig = rig();
    rig.playing();
    rig.runtime.set_active(false);
    rig.runtime.foreground(OTHER);
    rig.runtime.set_active(true);
    assert_eq!((rig.stopped(), rig.started()), (GAME, OTHER));
    rig.runtime.set_active(false);
    rig.runtime.foreground(SHELL);
    rig.runtime.set_active(true);
    assert_eq!(rig.stopped(), OTHER);
    rig.nothing_more();
}
