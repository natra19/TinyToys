//! The threads that talk to Windows, and how their answers get back to the UI thread.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use tt_core::perf::fps::{AccessChange, Membership};
use tt_win::fps_access::Outcome;

use super::{AccessApi, Fps, Inner};

/// Called on a worker thread.
pub type Post = Arc<dyn Fn(Reply) + Send + Sync>;

/// What a worker found; only [`Fps::deliver`] reads it.
pub struct Reply(pub(super) Answer);

#[derive(Clone, Copy)]
pub(super) enum Answer {
    Read {
        epoch: u64,
        membership: Option<Membership>,
    },
    BeforeAdd {
        membership: Option<Membership>,
    },
    Changed {
        change: AccessChange,
        outcome: Outcome,
        membership: Option<Membership>,
    },
}

thread_local! {
    /// The app's one [`Fps`], for the answers that come through the event loop.
    static ACTIVE: RefCell<Weak<Inner>> = const { RefCell::new(Weak::new()) };
}

pub(super) fn on_event_loop(api: Arc<dyn AccessApi>) -> Fps {
    let post: Post = Arc::new(|reply: Reply| {
        // fails only once the event loop is gone, when nothing is left to show
        drop(slint::invoke_from_event_loop(move || {
            if let Some(inner) = ACTIVE.with_borrow(Weak::upgrade) {
                Fps(inner).deliver(reply);
            }
        }));
    });
    let fps = Fps::new(api, post);
    ACTIVE.set(Rc::downgrade(&fps.0));
    fps
}

/// Runs `job` on its own thread. `failed` is the answer if it panics, and is returned if no
/// thread can be started.
pub(super) fn spawn(
    api: Arc<dyn AccessApi>,
    post: Post,
    job: impl FnOnce(&dyn AccessApi) -> Answer + Send + 'static,
    failed: Answer,
) -> Result<(), Reply> {
    let spawned = std::thread::Builder::new()
        .name("performance-fps-access".to_owned())
        .spawn(move || {
            let answer = catch_unwind(AssertUnwindSafe(|| job(api.as_ref()))).unwrap_or(failed);
            post(Reply(answer));
        });
    spawned.map(drop).map_err(|error| {
        tracing::error!(%error, "FPS access thread not started");
        Reply(failed)
    })
}
