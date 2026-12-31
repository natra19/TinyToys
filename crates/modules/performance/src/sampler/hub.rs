//! The owner of the one sampler thread. It starts with the first consumer and ends when the
//! last one leaves.

use std::cell::RefCell;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tt_core::perf::{Demand, PerfSample};

use super::{Consumer, Order, Source, run};
use crate::engine::Worker;

/// Where the samples of one consumer go. Called on the sampler thread.
pub(crate) type Sink = Box<dyn Fn(PerfSample) + Send>;
pub(crate) type MakeSource = Arc<dyn Fn() -> Box<dyn Source> + Send + Sync>;

type Sinks = Arc<Mutex<[Option<Sink>; 4]>>;

pub(crate) struct Hub {
    make_source: MakeSource,
    worker: RefCell<Option<Worker<Order>>>,
    sinks: Sinks,
}

impl Source for Box<dyn Source> {
    fn sample(&mut self, demand: &Demand) -> PerfSample {
        (**self).sample(demand)
    }

    fn release(&mut self, demand: &Demand) {
        (**self).release(demand);
    }

    fn retry(&mut self) {
        (**self).retry();
    }
}

impl Hub {
    pub(crate) fn new(make_source: MakeSource) -> Self {
        Self {
            make_source,
            worker: RefCell::new(None),
            sinks: Sinks::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn windows() -> Self {
        Self::new(super::Windows::make())
    }

    /// Takes the consumer's samples from now on; its demand is still nothing.
    pub(crate) fn join(&self, consumer: Consumer, sink: Sink) -> std::io::Result<()> {
        self.set(consumer, Some(sink));
        let mut worker = self.worker.borrow_mut();
        if worker.is_none() {
            let (make, sinks) = (self.make_source.clone(), self.sinks.clone());
            *worker = Some(Worker::start(
                "performance-sampler",
                move |orders, stopped| {
                    run(make(), &orders, stopped, |consumer, sample| {
                        let sinks = sinks.lock().unwrap_or_else(PoisonError::into_inner);
                        if let Some(sink) = &sinks[consumer as usize]
                            && !stopped.load(Ordering::SeqCst)
                        {
                            sink(sample);
                        }
                    });
                },
            )?);
        }
        Ok(())
    }

    /// Ignored while there is no thread.
    pub(crate) fn send(&self, order: Order) {
        if let Some(worker) = self.worker.borrow().as_ref() {
            worker.send(order);
        }
    }

    /// Drops the consumer's demand. Without another consumer the thread ends.
    pub(crate) fn leave(&self, consumer: Consumer) {
        self.set(consumer, None);
        let used = self
            .sinks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .any(Option::is_some);
        if used {
            self.send(Order::Watch(consumer, Demand::default(), Duration::ZERO));
        } else if let Some(worker) = self.worker.borrow_mut().take() {
            worker.stop();
        }
    }

    #[cfg(test)]
    pub(crate) fn is_running(&self) -> bool {
        self.worker.borrow().is_some()
    }

    fn set(&self, consumer: Consumer, sink: Option<Sink>) {
        self.sinks.lock().unwrap_or_else(PoisonError::into_inner)[consumer as usize] = sink;
    }
}
