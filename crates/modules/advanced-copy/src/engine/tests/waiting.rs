//! Hotkeys pressed while a run is under way.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use tt_core::convert::Format;

use super::super::Engine;
use super::super::convert::Converter;
use super::super::worker::Worker;
use super::fake::{Clip, Fake};
use super::{Rig, options};

const TARGET: Option<u8> = Some(1);

/// A worker whose first run lasts until the sender is used, and the names of the runs done.
struct Held {
    worker: Worker<Fake>,
    release: mpsc::Sender<()>,
    ran: Arc<Mutex<Vec<&'static str>>>,
    stop: Arc<AtomicBool>,
    folder: tempfile::TempDir,
}

fn held(open_popup: bool) -> Held {
    let folder = tempfile::tempdir().expect("temp dir");
    let path = folder.path().to_path_buf();
    let stop: Arc<AtomicBool> = Arc::default();
    let worker = Worker::start(stop.clone(), move || {
        Engine::new(Fake::default(), path, Converter::default(), |_| {})
    })
    .expect("worker");
    let (release, gate) = mpsc::channel::<()>();
    let ran: Arc<Mutex<Vec<&'static str>>> = Arc::default();
    let seen = ran.clone();
    assert!(worker.run(move |engine| {
        gate.recv().expect("released");
        if open_popup {
            engine.open_popup(TARGET, &options());
        }
        seen.lock().expect("ran").push("first");
    }));
    Held {
        worker,
        release,
        ran,
        stop,
        folder,
    }
}

impl Held {
    fn press(&self, name: &'static str) {
        let ran = self.ran.clone();
        self.worker
            .run_or_wait(move |_| ran.lock().expect("ran").push(name));
    }

    /// Lets the first run end and returns what ran.
    fn finish(self) -> Vec<&'static str> {
        self.release.send(()).expect("release");
        // answered once every run before it is over
        let (done, over) = mpsc::channel();
        self.worker.post(move |_| done.send(()).expect("done"));
        over.recv_timeout(Duration::from_secs(5)).expect("over");
        self.worker.stop();
        drop(self.folder);
        self.ran.lock().expect("ran").clone()
    }
}

#[test]
fn only_the_newest_hotkey_waits_and_then_runs() {
    let held = held(false);
    held.press("second");
    held.press("third");
    assert_eq!(held.finish(), ["first", "third"]);
}

#[test]
fn the_tray_restore_does_not_wait() {
    let held = held(false);
    assert!(!held.worker.run(|_| {}));
    assert_eq!(held.finish(), ["first"]);
}

#[test]
fn a_stop_drops_the_waiting_hotkey() {
    let held = held(false);
    held.press("second");
    held.stop.store(true, Ordering::SeqCst);
    assert_eq!(held.finish(), ["first"]);
}

#[test]
fn an_open_popup_drops_the_waiting_hotkey() {
    let held = held(true);
    held.press("second");
    assert_eq!(held.finish(), ["first"]);
}

#[test]
fn a_waiting_action_brings_the_restore_forward() {
    let mut rig = Rig::new();
    rig.engine.desktop.clip = Clip::text("a");
    rig.engine.hurry.store(true, Ordering::SeqCst);
    let mut options = options();
    options.restore_delay = Duration::from_secs(5);
    rig.engine.paste_direct(TARGET, Format::PlainText, &options);
    let desktop = &rig.engine.desktop;
    let waited = desktop.restored_at.expect("restored") - desktop.sent_at.expect("sent");
    assert_eq!(waited, Duration::from_millis(500));
}
