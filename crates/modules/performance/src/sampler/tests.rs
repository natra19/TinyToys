use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::{self, Sender};

use tt_core::perf::Parts;

use super::*;
use crate::engine::Worker;

const LONG: Duration = Duration::from_secs(600);
const WAIT: Duration = Duration::from_secs(10);

#[derive(Debug, PartialEq)]
enum Call {
    Sample(Demand),
    Release(Demand),
    Retry,
}

struct Fake {
    calls: Sender<Call>,
    /// Each sample waits for one message, if there is a gate.
    gate: Option<mpsc::Receiver<()>>,
    dropped: Arc<AtomicUsize>,
    panics: bool,
}

impl Source for Fake {
    fn sample(&mut self, demand: &Demand) -> PerfSample {
        let _ = self.calls.send(Call::Sample(*demand));
        assert!(!self.panics, "made to fail");
        if let Some(gate) = &self.gate {
            let _ = gate.recv_timeout(WAIT);
        }
        PerfSample {
            at: Instant::now(),
            processes: None,
            totals: None,
            devices: Vec::new(),
            connections: None,
        }
    }

    fn release(&mut self, demand: &Demand) {
        let _ = self.calls.send(Call::Release(*demand));
    }

    fn retry(&mut self) {
        let _ = self.calls.send(Call::Retry);
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.dropped.fetch_add(1, Ordering::SeqCst);
    }
}

struct Rig {
    worker: Worker<Order>,
    calls: mpsc::Receiver<Call>,
    samples: mpsc::Receiver<PerfSample>,
    dropped: Arc<AtomicUsize>,
}

fn rig(gate: Option<mpsc::Receiver<()>>) -> Rig {
    rig_of(gate, false)
}

fn rig_of(gate: Option<mpsc::Receiver<()>>, panics: bool) -> Rig {
    let (calls_in, calls) = mpsc::channel();
    let (samples_in, samples) = mpsc::channel();
    let dropped = Arc::new(AtomicUsize::new(0));
    let fake = Fake {
        calls: calls_in,
        gate,
        dropped: dropped.clone(),
        panics,
    };
    let worker = Worker::start("sampler-test", move |orders, stopped| {
        run(fake, &orders, stopped, |_, sample| {
            if !stopped.load(Ordering::SeqCst) {
                let _ = samples_in.send(sample);
            }
        });
    })
    .unwrap();
    Rig {
        worker,
        calls,
        samples,
        dropped,
    }
}

fn processes() -> Demand {
    Demand {
        processes: true,
        ..Demand::default()
    }
}

#[test]
fn without_a_demand_nothing_is_called() {
    let rig = rig(None);
    rig.worker.send(Order::Watch(
        Consumer::Window,
        Demand::default(),
        Duration::from_millis(1),
    ));
    rig.worker.send(Order::SampleNow(Consumer::Window));
    // nothing to wait for: an empty channel for a while is the check
    assert!(rig.calls.recv_timeout(Duration::from_millis(100)).is_err());
    rig.worker.stop();
    assert_eq!(rig.calls.try_iter().count(), 0);
}

#[test]
fn a_demand_and_sample_now_sample_at_once_and_each_change_releases() {
    let rig = rig(None);
    rig.worker
        .send(Order::Watch(Consumer::Window, processes(), LONG));
    let next = || rig.calls.recv_timeout(WAIT).unwrap();
    assert_eq!(next(), Call::Release(processes()));
    assert_eq!(next(), Call::Sample(processes()));
    rig.worker.send(Order::SampleNow(Consumer::Window));
    assert_eq!(next(), Call::Sample(processes()));
    // the same demand again is not a change
    rig.worker
        .send(Order::Watch(Consumer::Window, processes(), LONG));
    rig.worker.send(Order::Retry(Consumer::Window));
    assert_eq!(next(), Call::Retry);
    assert_eq!(next(), Call::Sample(processes()));
    rig.worker
        .send(Order::Watch(Consumer::Window, Demand::default(), LONG));
    assert_eq!(next(), Call::Release(Demand::default()));
    rig.worker.send(Order::SampleNow(Consumer::Window));
    rig.worker.stop();
    assert_eq!(rig.calls.try_iter().count(), 0);
}

#[test]
fn samples_repeat_at_the_interval() {
    let rig = rig(None);
    rig.worker.send(Order::Watch(
        Consumer::Window,
        processes(),
        Duration::from_millis(5),
    ));
    for _ in 0..3 {
        rig.samples.recv_timeout(WAIT).unwrap();
    }
}

#[test]
fn a_slow_sample_is_followed_by_a_whole_interval() {
    let mut schedule = Wish {
        interval: Duration::from_secs(1),
        ..Wish::default()
    };
    let start = Instant::now();
    schedule.sampled(start, start + Duration::from_millis(300));
    assert_eq!(schedule.due, Some(start + Duration::from_secs(1)));
    schedule.sampled(start, start + Duration::from_secs(5));
    assert_eq!(schedule.due, Some(start + Duration::from_secs(6)));
}

#[test]
fn stop_returns_during_a_slow_sample_and_the_thread_ends_by_itself() {
    let (open, gate) = mpsc::channel();
    let rig = rig(Some(gate));
    rig.worker
        .send(Order::Watch(Consumer::Window, processes(), LONG));
    assert_eq!(
        rig.calls.recv_timeout(WAIT).unwrap(),
        Call::Release(processes())
    );
    rig.calls.recv_timeout(WAIT).unwrap();
    let started = Instant::now();
    rig.worker.stop();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(rig.dropped.load(Ordering::SeqCst), 0, "still sampling");
    open.send(()).unwrap();
    // the publisher goes with the thread, having sent nothing
    assert_eq!(
        rig.samples.recv_timeout(WAIT),
        Err(RecvTimeoutError::Disconnected)
    );
    assert_eq!(rig.dropped.load(Ordering::SeqCst), 1);
}

#[test]
fn a_crashed_sample_releases_the_sources() {
    let rig = rig_of(None, true);
    rig.worker
        .send(Order::Watch(Consumer::Window, processes(), LONG));
    let next = || rig.calls.recv_timeout(WAIT).unwrap();
    assert_eq!(next(), Call::Release(processes()));
    assert_eq!(next(), Call::Sample(processes()));
    assert_eq!(next(), Call::Release(Demand::default()));
}

/// Records what one tick asks for.
#[derive(Default)]
struct Ticks(Vec<Demand>);

impl Source for Ticks {
    fn sample(&mut self, demand: &Demand) -> PerfSample {
        self.0.push(*demand);
        crate::overlay::fake::sample(vec![
            crate::overlay::fake::cpu(crate::overlay::fake::cpu_of(1.0)),
            crate::overlay::fake::memory(1),
        ])
    }

    fn release(&mut self, _: &Demand) {}

    fn retry(&mut self) {}
}

fn memory_only() -> Demand {
    Demand {
        parts: Parts {
            memory: true,
            ..Parts::default()
        },
        ..Demand::default()
    }
}

fn tick(schedule: &mut Schedule, at: Instant, source: &mut Ticks) -> Vec<(Consumer, usize)> {
    let mut served = Vec::new();
    schedule.tick(at, source, &mut |consumer, sample| {
        served.push((consumer, sample.devices.len()));
    });
    served
}

#[test]
fn one_tick_serves_both_and_each_gets_only_its_own() {
    let mut schedule = Schedule::default();
    let mut source = Ticks::default();
    let second = Duration::from_secs(1);
    let window = Demand {
        device_summaries: true,
        ..Demand::default()
    };
    schedule.apply(
        Order::Watch(Consumer::Window, window, second * 2),
        &mut source,
    );
    schedule.apply(
        Order::Watch(Consumer::Overlay, memory_only(), second),
        &mut source,
    );
    let start = Instant::now();
    let served = tick(&mut schedule, start, &mut source);
    assert_eq!(served, [(Consumer::Window, 2), (Consumer::Overlay, 1)]);
    assert_eq!(source.0, [window.merged(memory_only())]);
    // the overlay alone in between, then both again
    let served = tick(&mut schedule, start + second, &mut source);
    assert_eq!(served, [(Consumer::Overlay, 1)]);
    assert_eq!(source.0[1], memory_only());
    let served = tick(&mut schedule, start + second * 2, &mut source);
    assert_eq!(served.len(), 2);
    assert_eq!(source.0.len(), 3);
}

#[test]
fn a_paused_window_leaves_the_overlay_sampling() {
    let mut schedule = Schedule::default();
    let mut source = Ticks::default();
    let second = Duration::from_secs(1);
    schedule.apply(
        Order::Watch(Consumer::Window, processes(), second),
        &mut source,
    );
    schedule.apply(
        Order::Watch(Consumer::Overlay, memory_only(), second),
        &mut source,
    );
    schedule.apply(
        Order::Watch(Consumer::Window, Demand::default(), second),
        &mut source,
    );
    let served = tick(&mut schedule, Instant::now(), &mut source);
    assert_eq!(served, [(Consumer::Overlay, 1)]);
    assert_eq!(source.0, [memory_only()]);
}

#[test]
fn the_thread_lives_while_either_consumer_needs_it() {
    let (make, demands) = crate::overlay::fake::source();
    let hub = Hub::new(make);
    assert!(!hub.is_running());
    hub.join(Consumer::Window, Box::new(|_| {})).unwrap();
    hub.join(Consumer::Overlay, Box::new(|_| {})).unwrap();
    hub.send(Order::Watch(Consumer::Overlay, memory_only(), LONG));
    assert_eq!(demands.recv_timeout(WAIT).unwrap(), memory_only());
    // the window closes: only what the overlay needs is read
    hub.leave(Consumer::Window);
    assert!(hub.is_running());
    hub.send(Order::SampleNow(Consumer::Overlay));
    assert_eq!(demands.recv_timeout(WAIT).unwrap(), memory_only());
    hub.leave(Consumer::Overlay);
    assert!(!hub.is_running());
}

/// The real source, on this PC: what a plain snapshot and the connections cost is read and
/// no more.
#[test]
fn a_plain_snapshot_opens_no_process_and_connections_come_only_when_demanded() {
    let mut source = windows::Windows::default();
    let plain = Demand {
        process_snapshot: true,
        ..Demand::default()
    };
    let sample = source.sample(&plain);
    assert!(sample.totals.is_none() && sample.devices.is_empty() && sample.connections.is_none());
    let list = sample.processes.expect("demanded").expect("readable");
    assert!(!list.processes.is_empty() && list.facts.is_empty() && list.gpu.is_err());
    assert!(
        list.processes
            .iter()
            .all(|p| !p.has_window && !p.not_responding)
    );

    let connections = Demand {
        connections: true,
        ..Demand::default()
    };
    let sample = source.sample(&connections);
    assert!(sample.processes.is_some() && sample.connections.is_some());
    let filtered = only(&sample, &plain);
    assert!(filtered.processes.is_some() && filtered.connections.is_none());
}

/// The schedule alone, with the time given: who is served at which second.
mod recorder {
    use std::cell::RefCell;

    use super::*;

    struct Reads(Vec<Demand>);

    impl Source for Reads {
        fn sample(&mut self, demand: &Demand) -> PerfSample {
            self.0.push(*demand);
            PerfSample {
                at: Instant::now(),
                processes: None,
                totals: None,
                devices: Vec::new(),
                connections: None,
            }
        }
        fn release(&mut self, _: &Demand) {}
        fn retry(&mut self) {}
    }

    fn recorder_demand() -> Demand {
        Demand {
            process_snapshot: true,
            ..Demand::default()
        }
    }

    fn window_demand() -> Demand {
        Demand {
            processes: true,
            ..Demand::default()
        }
    }

    /// Ticks every 100 ms of made-up time and says when each consumer got a sample.
    fn run_for(schedule: &mut Schedule, reads: &mut Reads, seconds: u64) -> Vec<(Consumer, f64)> {
        let start = Instant::now();
        let served = RefCell::new(Vec::new());
        for step in 1..=seconds * 10 {
            let now = start + Duration::from_millis(step * 100);
            schedule.tick(now, reads, &mut |consumer, _| {
                served.borrow_mut().push((consumer, step as f64 / 10.0));
            });
        }
        served.into_inner()
    }

    fn times(served: &[(Consumer, f64)], of: Consumer) -> Vec<f64> {
        served.iter().filter(|s| s.0 == of).map(|s| s.1).collect()
    }

    fn watch(schedule: &mut Schedule, reads: &mut Reads, consumer: Consumer, seconds: u64) {
        let demand = match consumer {
            Consumer::Recorder => recorder_demand(),
            _ => window_demand(),
        };
        let order = Order::Watch(consumer, demand, Duration::from_secs(seconds));
        schedule.apply(order, reads);
    }

    #[test]
    fn alone_it_reads_every_ten_seconds() {
        let (mut schedule, mut reads) = (Schedule::default(), Reads(Vec::new()));
        watch(&mut schedule, &mut reads, Consumer::Recorder, 10);
        let served = run_for(&mut schedule, &mut reads, 35);
        assert_eq!(served.len(), 4);
        assert_eq!(reads.0.len(), 4);
    }

    #[test]
    fn beside_a_window_it_adds_no_read_and_moves_none_of_the_window_s() {
        let (mut schedule, mut reads) = (Schedule::default(), Reads(Vec::new()));
        watch(&mut schedule, &mut reads, Consumer::Window, 5);
        let alone = times(&run_for(&mut schedule, &mut reads, 60), Consumer::Window);

        let (mut schedule, mut reads) = (Schedule::default(), Reads(Vec::new()));
        watch(&mut schedule, &mut reads, Consumer::Window, 5);
        // the recorder comes when the window has just sampled
        schedule.tick(Instant::now(), &mut reads, &mut |_, _| {});
        reads.0.clear();
        watch(&mut schedule, &mut reads, Consumer::Recorder, 10);
        let served = run_for(&mut schedule, &mut reads, 60);
        let window = times(&served, Consumer::Window);
        assert_eq!(window.len(), reads.0.len(), "no read of its own");
        assert!(window.len() >= alone.len() - 1);
        for pair in times(&served, Consumer::Recorder).windows(2) {
            assert!((7.5..=12.5).contains(&(pair[1] - pair[0])), "{pair:?}");
        }
    }

    #[test]
    fn a_paused_window_leaves_the_recorder_its_own_beat() {
        let (mut schedule, mut reads) = (Schedule::default(), Reads(Vec::new()));
        watch(&mut schedule, &mut reads, Consumer::Window, 1);
        watch(&mut schedule, &mut reads, Consumer::Recorder, 10);
        let order = Order::Watch(Consumer::Window, Demand::default(), Duration::from_secs(1));
        schedule.apply(order, &mut reads);
        let served = run_for(&mut schedule, &mut reads, 25);
        assert_eq!(times(&served, Consumer::Recorder).len(), 3);
        assert!(reads.0.iter().all(|demand| *demand == recorder_demand()));
    }

    #[test]
    fn a_crash_takes_the_recorder_up_again_a_few_times_only() {
        let (mut schedule, mut reads) = (Schedule::default(), Reads(Vec::new()));
        watch(&mut schedule, &mut reads, Consumer::Window, 1);
        watch(&mut schedule, &mut reads, Consumer::Recorder, 10);
        let mut restarts = 0;
        for _ in 0..RECORDER_RESTARTS {
            schedule = schedule.after_crash(&mut restarts);
            assert_eq!(schedule.demanded(), recorder_demand());
        }
        assert!(schedule.after_crash(&mut restarts).next_due().is_none());
    }
}
