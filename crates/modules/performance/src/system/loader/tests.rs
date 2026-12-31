//! AC-S1 with fake sources: slow, failing and panicking sections.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tt_core::perf::system::{Section, SectionId, SystemError, SystemSource};

use super::*;
use crate::engine::Worker;
use crate::system::samples::section;

const PATIENCE: Duration = Duration::from_secs(10);

/// Announces each section; `Motherboard` waits for the gate when there is one.
struct Fake {
    asked: Sender<SectionId>,
    gate: Option<Arc<Mutex<Receiver<()>>>>,
}

impl SystemSource for Fake {
    fn load_section(&mut self, id: SectionId) -> Result<Section, SystemError> {
        let _ = self.asked.send(id);
        match id {
            SectionId::Processor => Err(SystemError::Windows(5)),
            SectionId::Memory => panic!("made-up crash"),
            SectionId::Motherboard => {
                if let Some(gate) = &self.gate {
                    let _ = gate.lock().expect("gate").recv_timeout(PATIENCE);
                }
                Ok(section(id))
            }
            SectionId::Graphics => Ok(section(SectionId::Windows)),
            _ => Ok(section(id)),
        }
    }
}

type Answer = (u64, SectionId, Result<(), SystemError>);

struct Rig {
    worker: Worker<Load>,
    asked: Receiver<SectionId>,
    answers: Receiver<Answer>,
    gate: Sender<()>,
}

fn rig(slow: bool) -> Rig {
    rig_with(slow, PATIENCE, 1)
}

fn rig_with(slow: bool, patience: Duration, most_stuck: usize) -> Rig {
    let limits = Limits {
        patience,
        most_stuck,
        stuck: Box::leak(Box::default()),
    };
    let (asked_in, asked) = mpsc::channel();
    let (answers_in, answers) = mpsc::channel();
    let (gate, waiting) = mpsc::channel();
    let waiting = slow.then(|| Arc::new(Mutex::new(waiting)));
    let worker = Worker::start("system-test", move |orders, stopped| {
        let make = move || Fake {
            asked: asked_in.clone(),
            gate: waiting.clone(),
        };
        run(make, limits, &orders, stopped, |generation, id, result| {
            let _ = answers_in.send((generation, id, result.map(drop)));
        });
    })
    .expect("thread");
    Rig {
        worker,
        asked,
        answers,
        gate,
    }
}

impl Rig {
    fn load(&self, generation: u64, sections: &[SectionId]) {
        self.worker.send(Load {
            generation,
            sections: sections.to_vec(),
        });
    }

    fn answer(&self) -> Answer {
        self.answers.recv_timeout(PATIENCE).expect("an answer")
    }
}

#[test]
fn nothing_is_read_until_asked() {
    let rig = rig(false);
    let waited = rig.asked.recv_timeout(Duration::from_millis(50));
    assert!(waited.is_err());
}

#[test]
fn failures_and_panics_leave_the_other_sections() {
    use SectionId::{Graphics, Memory, Processor, Storage, Windows};
    let rig = rig(false);
    rig.load(1, &[Windows, Processor, Memory, Graphics, Storage]);
    let got: Vec<_> = (0..5).map(|_| rig.answer()).collect();
    assert_eq!(
        got,
        [
            (1, Windows, Ok(())),
            (1, Processor, Err(SystemError::Windows(5))),
            (1, Memory, Err(SystemError::Panicked)),
            (1, Graphics, Err(SystemError::Malformed)),
            (1, Storage, Ok(())),
        ]
    );
}

#[test]
fn refresh_while_loading_drops_what_the_old_load_still_waited_for() {
    use SectionId::{Motherboard, Storage, Windows};
    let rig = rig(true);
    rig.load(1, &[Motherboard, Storage]);
    assert_eq!(rig.asked.recv_timeout(PATIENCE), Ok(Motherboard));
    rig.load(2, &[Windows]);
    rig.gate.send(()).expect("open");
    assert_eq!(rig.answer(), (1, Motherboard, Ok(())));
    assert_eq!(rig.answer(), (2, Windows, Ok(())));
    assert_eq!(rig.asked.recv_timeout(PATIENCE), Ok(Windows));
}

#[test]
fn closing_while_a_section_is_slow_does_not_wait_and_publishes_nothing() {
    use SectionId::{Motherboard, Windows};
    let rig = rig(true);
    rig.load(1, &[Motherboard, Windows]);
    assert_eq!(rig.asked.recv_timeout(PATIENCE), Ok(Motherboard));
    // returns although the source is still inside the slow call, which only the gate ends
    rig.worker.stop();
    rig.gate.send(()).expect("open");
    // the thread ends and drops its senders without an answer
    let after = rig.answers.recv_timeout(PATIENCE);
    assert_eq!(after, Err(mpsc::RecvTimeoutError::Disconnected));
    assert!(rig.asked.try_recv().is_err());
}

#[test]
fn a_hung_section_fails_and_the_others_and_a_retry_go_on() {
    use SectionId::{Motherboard, Storage, Windows};
    let rig = rig_with(true, Duration::from_millis(200), 2);
    rig.load(1, &[Motherboard, Storage]);
    assert_eq!(rig.answer(), (1, Motherboard, Err(SystemError::TimedOut)));
    assert_eq!(rig.answer(), (1, Storage, Ok(())));
    // one thread is stuck, the one now reading goes on
    rig.load(2, &[Windows]);
    assert_eq!(rig.answer(), (2, Windows, Ok(())));
    // when that one hangs as well, the limit is reached and nothing further is started
    rig.load(3, &[Motherboard, Storage]);
    assert_eq!(rig.answer(), (3, Motherboard, Err(SystemError::TimedOut)));
    assert_eq!(rig.answer(), (3, Storage, Err(SystemError::TimedOut)));
    drop(rig.gate);
}
