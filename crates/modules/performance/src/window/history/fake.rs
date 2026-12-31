//! A made-up history: what the view asked for, and records answered by the test.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use tt_core::convert::LocalTime;

use super::source::{Archive, HistoryEvent, Loaded, keeps_processes};
use crate::record::view_model::Timeline;
use crate::record::{ProcessUse, Record, Totals};
use crate::window::fake::Rig;

/// Tue 29 Dec 2026, 14:45:00 at UTC+1.
pub(crate) const NOW: i64 = 1_798_551_900_000;
pub(crate) const HOUR: i64 = 3_600_000;
pub(crate) const DAY: i64 = 24 * HOUR;
/// Midnight UTC of 29 Dec 2026.
const TODAY: i64 = 1_798_502_400_000;

#[derive(Default)]
pub(crate) struct Fake {
    pub(crate) recording: Cell<bool>,
    pub(crate) save_failed: Cell<bool>,
    pub(crate) unreadable: Cell<bool>,
    /// What is on disk, oldest first.
    pub(crate) records: RefCell<Vec<Record>>,
    /// Loads not yet answered: from, to, request.
    pub(crate) asked: RefCell<Vec<(i64, i64, u64)>>,
    /// Every load ever asked for.
    pub(crate) loads: RefCell<Vec<(i64, i64)>>,
    /// Moments not yet answered: time, request.
    pub(crate) moments: RefCell<Vec<(i64, u64)>>,
    /// Every moment ever asked for.
    pub(crate) peeked: RefCell<Vec<i64>>,
    pub(crate) cleared: Cell<u32>,
    pub(crate) watched: Cell<bool>,
}

/// UTC+1, for dates of December 2026.
fn local(time_ms: i64) -> Option<LocalTime> {
    let shifted = time_ms + HOUR;
    let day = 29 + (shifted - TODAY).div_euclid(DAY);
    let seconds = shifted.rem_euclid(DAY) / 1000;
    let (year, month, day) = match day {
        1.. => (2026, 12, day),
        _ => (2026, 11, 30 + day),
    };
    Some(LocalTime {
        year,
        month,
        day: u8::try_from(day).ok()?,
        hour: (seconds / 3600) as u8,
        minute: (seconds / 60 % 60) as u8,
        second: (seconds % 60) as u8,
    })
}

impl Archive for Fake {
    fn recording(&self) -> bool {
        self.recording.get()
    }

    fn save_failed(&self) -> bool {
        self.save_failed.get()
    }

    fn load(&self, from_ms: i64, to_ms: i64, request: u64) {
        self.asked.borrow_mut().push((from_ms, to_ms, request));
        self.loads.borrow_mut().push((from_ms, to_ms));
    }

    fn moment(&self, time_ms: i64, request: u64) {
        self.moments.borrow_mut().push((time_ms, request));
        self.peeked.borrow_mut().push(time_ms);
    }

    fn clear(&self) {
        self.cleared.set(self.cleared.get() + 1);
        self.records.borrow_mut().clear();
    }

    fn watch(&self, on: bool) {
        self.watched.set(on);
    }

    fn now_ms(&self) -> i64 {
        NOW
    }

    fn local(&self, time_ms: i64) -> Option<LocalTime> {
        local(time_ms)
    }
}

impl Fake {
    fn loaded(&self, from_ms: i64, to_ms: i64) -> Loaded {
        let records = self.records.borrow();
        let wanted = records
            .iter()
            .filter(|r| (from_ms..=to_ms).contains(&r.time_ms));
        let mut timeline = Timeline::builder(keeps_processes(from_ms, to_ms));
        for record in wanted {
            timeline.push(record.clone());
        }
        Loaded {
            timeline: timeline.finish(),
            unreadable: self.unreadable.get(),
            oldest_day_ms: records.first().map(|r| r.time_ms.div_euclid(DAY) * DAY),
        }
    }

    /// Answers every load, also those the answers cause.
    pub(crate) fn answer(&self, rig: &Rig) {
        for _ in 0..50 {
            if self.asked.borrow().is_empty() && !self.moments.borrow().is_empty() {
                self.answer_moment(rig);
                continue;
            }
            let Some((from, to, request)) = self.asked.borrow_mut().pop() else {
                return;
            };
            let loaded = self.loaded(from, to);
            rig.window
                .history_event(HistoryEvent::Loaded(request, loaded));
            rig.settle();
        }
        panic!("the view keeps loading");
    }

    /// Answers the oldest question for a moment's processes.
    pub(crate) fn answer_moment(&self, rig: &Rig) {
        let (time, request) = self.moments.borrow_mut().remove(0);
        let processes = self
            .records
            .borrow()
            .iter()
            .rfind(|r| r.time_ms == time)
            .map(|r| r.processes.clone())
            .unwrap_or_default();
        rig.window
            .history_event(HistoryEvent::Moment(request, processes));
        rig.settle();
    }
}

/// A window with the made-up history attached.
pub(crate) fn attach(rig: &Rig, records: Vec<Record>, recording: bool) -> Rc<Fake> {
    let fake = Rc::new(Fake::default());
    fake.recording.set(recording);
    *fake.records.borrow_mut() = records;
    rig.window.attach_history(fake.clone());
    rig.settle();
    fake
}

fn names() -> [Arc<str>; 8] {
    [
        "compiler.exe",
        "browser.exe",
        "editor.exe",
        "game.exe",
        "server.exe",
        "chat.exe",
        "sync.exe",
        "explorer.exe",
    ]
    .map(Arc::from)
}

fn processes(names: &[Arc<str>; 8], busy: f32) -> Vec<ProcessUse> {
    let made = [
        (busy * 0.7, 2150, 4),
        (12.0, 1840, 12),
        (6.0, 1430, 9),
        (4.0, 2660, 1),
        (2.0, 310, 3),
        (1.0, 610, 3),
        (1.0, 110, 1),
        (0.0, 190, 1),
    ];
    names
        .iter()
        .zip(made)
        .map(|(name, (cpu, memory, count))| ProcessUse {
            name: name.clone(),
            cpu_percent: Some(cpu),
            memory_mb: Some(memory),
            count,
        })
        .collect()
}

/// A record every 10 s of the `length` before [`NOW`], with a busy stretch at 78 %, full
/// memory around 55 % and nothing inside `gaps` (fractions of the length).
pub(crate) fn history(length: i64, gaps: &[(f64, f64)]) -> Vec<Record> {
    let names = names();
    let count = length / 10_000;
    (0..count)
        .filter_map(|at| {
            let x = at as f64 / count as f64;
            if gaps.iter().any(|&(a, b)| x > a && x < b) {
                return None;
            }
            let wave = |a: f64, b: f64| ((x * a).sin() * (x * b).cos()).abs() as f32;
            let peak = (x - 0.78).abs() < 0.015;
            let full = (x - 0.55).abs() < 0.02;
            let cpu = if peak {
                95.0 + wave(900.0, 70.0) * 4.0
            } else {
                12.0 + wave(61.0, 17.0) * 55.0
            };
            let memory = if full { 15_100 } else { 9_000 } + (wave(23.0, 5.0) * 900.0) as u32;
            Some(Record {
                time_ms: NOW - length + (at + 1) * 10_000,
                totals: Totals {
                    cpu_percent: Some(cpu),
                    memory_used_mb: Some(memory),
                    memory_total_mb: Some(16_077),
                    disk_active_percent: Some(wave(83.0, 29.0) * 45.0),
                    disk_read_bytes_per_s: Some(9 << 20),
                    disk_write_bytes_per_s: Some(3 << 20),
                    receive_bytes_per_s: Some(200_000 + (wave(47.0, 13.0) * 4e6) as u64),
                    send_bytes_per_s: Some(100_000 + (wave(31.0, 41.0) * 9e5) as u64),
                    gpu_percent: Some(10.0 + wave(37.0, 53.0) * 60.0),
                },
                processes: processes(&names, cpu),
            })
        })
        .collect()
}
