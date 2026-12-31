//! Events wait here for the event loop, so that their handler may call back into the window or
//! drop it.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use slint::Timer;

use super::Guard;

pub(super) struct Outbox<E> {
    queue: RefCell<VecDeque<E>>,
    handler: Box<dyn Fn(E)>,
    guard: Guard,
    closed: Cell<bool>,
}

impl<E: 'static> Outbox<E> {
    pub(super) fn new(guard: Guard, handler: impl Fn(E) + 'static) -> Rc<Self> {
        Rc::new(Self {
            queue: RefCell::default(),
            handler: Box::new(handler),
            guard,
            closed: Cell::new(false),
        })
    }

    /// Runs one of the window's own callbacks behind the guard.
    pub(super) fn run(&self, run: impl FnOnce()) {
        let mut run = Some(run);
        (self.guard)(&mut || {
            if let Some(run) = run.take() {
                run();
            }
        });
    }

    pub(super) fn send(self: &Rc<Self>, event: E) {
        if self.closed.get() {
            return;
        }
        let first = self.queue.borrow().is_empty();
        self.queue.borrow_mut().push_back(event);
        if !first {
            return;
        }
        // the strong reference keeps the queue alive while a handler drops the window
        let this = self.clone();
        Timer::single_shot(Duration::ZERO, move || {
            loop {
                let next = this.queue.borrow_mut().pop_front();
                match next {
                    Some(event) if !this.closed.get() => this.run(|| (this.handler)(event)),
                    _ => break,
                }
            }
        });
    }

    /// The window is dropped: nothing is reported any more.
    pub(super) fn close(&self) {
        self.closed.set(true);
    }
}
