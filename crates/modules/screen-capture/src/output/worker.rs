//! Work off the UI thread, with the result brought back to it.
//!
//! The waiting closures stay on the UI thread, so they may hold windows and `Rc`s. Dropping
//! [`Workers`] forgets them and joins the threads. In tests the work runs at once and the
//! result waits for [`pump`], so that no event loop is needed.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::thread::JoinHandle;

type Waiting = Box<dyn FnOnce(Box<dyn Any>)>;
type Stream = Rc<RefCell<dyn FnMut(Box<dyn Any>)>>;

thread_local! {
    static WAITING: RefCell<HashMap<u64, Waiting>> = RefCell::new(HashMap::new());
    static STREAMS: RefCell<HashMap<u64, Stream>> = RefCell::new(HashMap::new());
    static NEXT: Cell<u64> = const { Cell::new(0) };
}

#[cfg(test)]
thread_local! {
    static QUEUE: RefCell<Vec<(u64, Box<dyn Any>)>> = const { RefCell::new(Vec::new()) };
}

fn deliver(id: u64, value: Box<dyn Any>) {
    if let Some(done) = WAITING.with_borrow_mut(|waiting| waiting.remove(&id)) {
        done(value);
    } else if let Some(each) = STREAMS.with_borrow(|streams| streams.get(&id).cloned()) {
        (each.borrow_mut())(value);
    }
}

/// Queues `value` for `id` on the UI thread.
fn post<T: Send + 'static>(id: u64, value: T) {
    #[cfg(test)]
    QUEUE.with_borrow_mut(|queue| queue.push((id, Box::new(value))));
    #[cfg(not(test))]
    if slint::invoke_from_event_loop(move || deliver(id, Box::new(value))).is_err() {
        tracing::debug!("a capture result came after the event loop ended");
    }
}

/// Delivers what the tests' workers produced, also what that leads to.
#[cfg(test)]
pub(crate) fn pump() {
    loop {
        let queued = QUEUE.with_borrow_mut(std::mem::take);
        if queued.is_empty() {
            return;
        }
        for (id, value) in queued {
            deliver(id, value);
        }
    }
}

pub(crate) struct Workers {
    name: &'static str,
    threads: Vec<JoinHandle<()>>,
    mine: Vec<u64>,
    streams: Vec<u64>,
}

impl Default for Workers {
    fn default() -> Self {
        Self::named("capture-output")
    }
}

impl Workers {
    /// Threads of this name.
    pub(crate) fn named(name: &'static str) -> Self {
        Self {
            name,
            threads: Vec::new(),
            mine: Vec::new(),
            streams: Vec::new(),
        }
    }

    /// A function that may be called from any thread, any number of times; `each` then runs
    /// on this one, until these workers are dropped.
    pub(crate) fn stream<T: Send + 'static>(
        &mut self,
        mut each: impl FnMut(T) + 'static,
    ) -> impl Fn(T) + Send + 'static {
        let id = NEXT.replace(NEXT.get() + 1);
        let each: Stream = Rc::new(RefCell::new(move |value: Box<dyn Any>| {
            if let Ok(value) = value.downcast::<T>() {
                each(*value);
            }
        }));
        STREAMS.with_borrow_mut(|streams| streams.insert(id, each));
        self.streams.push(id);
        move |value: T| post(id, value)
    }

    /// A function that may be called from any thread, once; `done` then runs on this one.
    pub(crate) fn sender<T: Send + 'static>(
        &mut self,
        done: impl FnOnce(T) + 'static,
    ) -> impl FnOnce(T) + Send + 'static {
        let id = NEXT.replace(NEXT.get() + 1);
        WAITING.with_borrow_mut(|waiting| {
            self.mine.retain(|id| waiting.contains_key(id));
            waiting.insert(
                id,
                Box::new(move |value: Box<dyn Any>| {
                    if let Ok(value) = value.downcast::<T>() {
                        done(*value);
                    }
                }),
            );
        });
        self.mine.push(id);
        move |value: T| post(id, value)
    }

    /// Runs `work` on a thread of its own, then `done` with its result here.
    pub(crate) fn run<T: Send + 'static>(
        &mut self,
        work: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(T) + 'static,
    ) {
        let send = self.sender(done);
        if cfg!(test) {
            send(work());
            return;
        }
        self.threads.retain(|thread| !thread.is_finished());
        let spawned = std::thread::Builder::new()
            .name(self.name.to_owned())
            .spawn(move || send(work()));
        match spawned {
            Ok(thread) => self.threads.push(thread),
            Err(error) => tracing::error!(%error, "no thread for the capture output"),
        }
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        // fails only while this thread is ending, when nothing waits any more
        let _ = WAITING.try_with(|waiting| {
            let mut waiting = waiting.borrow_mut();
            for id in &self.mine {
                waiting.remove(id);
            }
        });
        let _ = STREAMS.try_with(|streams| {
            let mut streams = streams.borrow_mut();
            for id in &self.streams {
                streams.remove(id);
            }
        });
        for thread in self.threads.drain(..) {
            if thread.join().is_err() {
                tracing::error!("a capture output thread panicked");
            }
        }
    }
}
