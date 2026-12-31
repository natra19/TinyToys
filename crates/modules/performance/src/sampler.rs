//! The `performance-sampler` thread: reads what the demands of the window, the overlay and the
//! history recorder ask for, once per interval. With no demand it blocks on its channel: no
//! timer and no calls.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use tt_core::perf::{Demand, PerfSample};

mod facts;
mod hub;
mod windows;

pub(crate) use hub::{Hub, MakeSource, Sink};
pub(crate) use windows::Windows;

/// What is sampled. It lives on the sampler thread.
pub(crate) trait Source {
    fn sample(&mut self, demand: &Demand) -> PerfSample;
    /// Closes what `demand` does not need.
    fn release(&mut self, demand: &Demand);
    /// Tries failed sources again on their next use.
    fn retry(&mut self);
}

/// How often a crashed sampler takes the recorder up again, as nobody else would.
const RECORDER_RESTARTS: u32 = 3;

/// Who asks for samples. All share the one thread and its sources.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Consumer {
    Window,
    Overlay,
    /// The settings page's one read of what this PC can give.
    Check,
    /// The history recorder. It takes the samples of faster consumers where there are some,
    /// so that it adds no read between theirs.
    Recorder,
}

impl Consumer {
    const ALL: [Self; 4] = [Self::Window, Self::Overlay, Self::Check, Self::Recorder];
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Order {
    Watch(Consumer, Demand, Duration),
    SampleNow(Consumer),
    Retry(Consumer),
}

/// What one consumer wants and when.
#[derive(Clone, Copy, Default)]
struct Wish {
    demand: Demand,
    interval: Duration,
    /// `None` while nothing is demanded.
    due: Option<Instant>,
    /// When the last sample was started.
    started: Option<Instant>,
}

impl Wish {
    /// The next sample is one interval after this one started. After a sample slower than
    /// that, a whole interval passes first, so that samples never pile up.
    fn sampled(&mut self, started: Instant, finished: Instant) {
        self.started = Some(started);
        let next = started + self.interval;
        self.due = Some(if next > finished {
            next
        } else {
            finished + self.interval
        });
    }
}

#[derive(Default)]
struct Schedule {
    wishes: [Wish; 4],
}

impl Schedule {
    fn apply(&mut self, order: Order, source: &mut impl Source) {
        let now = Instant::now();
        match order {
            Order::Watch(consumer, demand, interval) => {
                let wish = &mut self.wishes[consumer as usize];
                let resized = interval != wish.interval;
                wish.interval = interval;
                if demand != wish.demand {
                    wish.demand = demand;
                    wish.due = (!demand.is_nothing()).then_some(now);
                    source.release(&self.demanded());
                } else if resized && wish.due.is_some_and(|due| due > now) {
                    wish.due = wish.started.map(|started| started + interval);
                }
            }
            Order::SampleNow(consumer) => self.now(consumer, now),
            Order::Retry(consumer) => {
                source.retry();
                self.now(consumer, now);
            }
        }
    }

    fn now(&mut self, consumer: Consumer, now: Instant) {
        let wish = &mut self.wishes[consumer as usize];
        wish.due = (!wish.demand.is_nothing()).then_some(now);
    }

    /// Everything that is demanded by anyone.
    fn demanded(&self) -> Demand {
        self.wishes
            .iter()
            .fold(Demand::default(), |all, wish| all.merged(wish.demand))
    }

    /// The recorder does not wake the thread while a faster consumer does: a read of its own
    /// would change the rates the other one sees.
    fn next_due(&self) -> Option<Instant> {
        let recorder = &self.wishes[Consumer::Recorder as usize];
        let rides = self
            .wishes
            .iter()
            .any(|wish| wish.due.is_some() && wish.interval < recorder.interval);
        Consumer::ALL
            .into_iter()
            .filter(|&c| !(rides && c == Consumer::Recorder))
            .filter_map(|c| self.wishes[c as usize].due)
            .min()
    }

    /// What is left after a crash: nothing but the recorder, which has no one to ask again.
    fn after_crash(&self, restarts: &mut u32) -> Self {
        let mut fresh = Self::default();
        let mut recorder = self.wishes[Consumer::Recorder as usize];
        if !recorder.demand.is_nothing() && *restarts < RECORDER_RESTARTS {
            *restarts += 1;
            recorder.due = Some(Instant::now() + recorder.interval);
            fresh.wishes[Consumer::Recorder as usize] = recorder;
        }
        fresh
    }

    /// Samples once for every consumer that is due, or so nearly due that a sample of its
    /// own would follow within half of the shortest interval.
    fn tick(
        &mut self,
        now: Instant,
        source: &mut impl Source,
        publish: &mut impl FnMut(Consumer, PerfSample),
    ) {
        if self.next_due().is_none_or(|due| due > now) {
            return;
        }
        let active = self.wishes.iter().filter(|wish| wish.due.is_some());
        let slack = active.map(|wish| wish.interval).min().unwrap_or_default() / 2;
        let served: Vec<Consumer> = Consumer::ALL
            .into_iter()
            .filter(|&c| {
                self.wishes[c as usize]
                    .due
                    .is_some_and(|due| due <= now + slack)
            })
            .collect();
        let demand = served.iter().fold(Demand::default(), |all, &c| {
            all.merged(self.wishes[c as usize].demand)
        });
        let sample = source.sample(&demand);
        let finished = Instant::now();
        for consumer in served {
            let wish = &mut self.wishes[consumer as usize];
            publish(consumer, only(&sample, &wish.demand));
            wish.sampled(now, finished);
        }
    }
}

/// The parts of a shared sample that `demand` asked for.
fn only(sample: &PerfSample, demand: &Demand) -> PerfSample {
    PerfSample {
        at: sample.at,
        processes: sample
            .processes
            .clone()
            .filter(|_| demand.wants_process_list()),
        totals: sample.totals.filter(|_| demand.processes),
        devices: sample
            .devices
            .iter()
            .filter(|device| demand.wants(device.id))
            .cloned()
            .collect(),
        connections: sample.connections.clone().filter(|_| demand.connections),
    }
}

/// Returns when the channel is disconnected or `stopped` is set.
pub(crate) fn run(
    mut source: impl Source,
    orders: &Receiver<Order>,
    stopped: &AtomicBool,
    mut publish: impl FnMut(Consumer, PerfSample),
) {
    let mut schedule = Schedule::default();
    let mut restarts = 0;
    loop {
        let order = match schedule.next_due() {
            None => match orders.recv() {
                Ok(order) => Some(order),
                Err(_) => return,
            },
            Some(due) => match orders.recv_timeout(due.saturating_duration_since(Instant::now())) {
                Ok(order) => Some(order),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
        };
        if stopped.load(Ordering::SeqCst) {
            return;
        }
        let done = catch_unwind(AssertUnwindSafe(|| {
            if let Some(order) = order {
                schedule.apply(order, &mut source);
                // only the latest demand is worth sampling
                while let Ok(order) = orders.try_recv() {
                    schedule.apply(order, &mut source);
                }
            }
            if !stopped.load(Ordering::SeqCst) {
                schedule.tick(Instant::now(), &mut source, &mut publish);
            }
        }));
        if done.is_err() {
            tracing::error!("the Performance sampler crashed; it waits for a new demand");
            schedule = schedule.after_crash(&mut restarts);
            // a demand of nothing would otherwise never release the sources
            let demanded = schedule.demanded();
            if catch_unwind(AssertUnwindSafe(|| source.release(&demanded))).is_err() {
                tracing::error!("the Performance sources could not be released");
            }
        }
    }
}

#[cfg(test)]
mod tests;
