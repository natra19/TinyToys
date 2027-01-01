//! The one thread of the window: jobs first, in order, then thumbnails, the last asked first.

use std::collections::VecDeque;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

use tt_core::capture::Picture;
use tt_core::convert::LocalTime;
use tt_win::recycle::Recycle;
use tt_win::shell_items::IconImage;

use super::disk::Disk;
use super::items::Listing;

/// What a picture is read for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Purpose {
    Edit,
    Pin,
    Read,
}

/// The file a thumbnail belongs to: a changed file gets a new one.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    pub path: PathBuf,
    pub modified: SystemTime,
    pub bytes: u64,
}

pub(crate) struct Wanted {
    pub key: Key,
    /// The square the picture is wanted in, in pixels.
    pub side: u32,
    pub video: bool,
}

pub(crate) enum Job {
    Scan {
        generation: u64,
        folders: Vec<PathBuf>,
    },
    CopyPicture(PathBuf),
    CopyFiles(Vec<PathBuf>),
    CopyText(String),
    Recycle(Vec<PathBuf>),
    DeleteForGood(Vec<PathBuf>),
    Rename {
        from: PathBuf,
        to: PathBuf,
    },
    Load {
        path: PathBuf,
        purpose: Purpose,
    },
    Open(PathBuf),
    OpenFolder(PathBuf),
    Reveal(PathBuf),
}

pub(crate) enum Reply {
    Listed {
        generation: u64,
        listing: Listing,
        today: LocalTime,
    },
    Copied(bool),
    Recycled {
        done: Vec<PathBuf>,
        /// No Recycle Bin takes them: untouched.
        cannot: Vec<PathBuf>,
        failed: usize,
    },
    Deleted {
        done: Vec<PathBuf>,
        failed: usize,
    },
    Renamed {
        from: PathBuf,
        to: PathBuf,
        result: Result<(), io::ErrorKind>,
    },
    Loaded {
        path: PathBuf,
        purpose: Purpose,
        picture: Option<Picture>,
    },
    /// Whether a file or folder opened, or was shown.
    Opened(bool),
    NoFolder,
    Shown(bool),
    Thumbnail {
        key: Key,
        side: u32,
        image: Option<IconImage>,
        length: Option<Duration>,
    },
}

pub(crate) fn execute(disk: &dyn Disk, job: Job) -> Reply {
    match job {
        Job::Scan {
            generation,
            folders,
        } => Reply::Listed {
            generation,
            listing: disk.scan(&folders),
            today: disk.today(),
        },
        Job::CopyPicture(path) => Reply::Copied(
            disk.load(&path)
                .is_some_and(|picture| disk.copy_picture(&picture, &path)),
        ),
        Job::CopyFiles(files) => Reply::Copied(disk.copy_files(&files)),
        Job::CopyText(text) => Reply::Copied(disk.copy_text(text)),
        Job::Recycle(paths) => {
            let (mut done, mut cannot, mut failed) = (Vec::new(), Vec::new(), 0);
            for path in paths {
                match disk.recycle(&path) {
                    Ok(Recycle::Recycled) => done.push(path),
                    Ok(Recycle::NotPossible) => cannot.push(path),
                    Err(error) => {
                        tracing::warn!(kind = ?error.kind(), "a capture was not deleted");
                        failed += 1;
                    }
                }
            }
            Reply::Recycled {
                done,
                cannot,
                failed,
            }
        }
        Job::DeleteForGood(paths) => {
            let (mut done, mut failed) = (Vec::new(), 0);
            for path in paths {
                match disk.delete_for_good(&path) {
                    Ok(()) => done.push(path),
                    Err(error) => {
                        tracing::warn!(kind = ?error.kind(), "a capture was not deleted");
                        failed += 1;
                    }
                }
            }
            Reply::Deleted { done, failed }
        }
        Job::Rename { from, to } => {
            let result = disk.rename(&from, &to).map_err(|error| error.kind());
            Reply::Renamed { from, to, result }
        }
        Job::Load { path, purpose } => Reply::Loaded {
            picture: disk.load(&path),
            path,
            purpose,
        },
        Job::Open(path) => Reply::Opened(disk.open(&path)),
        Job::OpenFolder(path) => {
            if path.is_dir() {
                Reply::Opened(disk.open(&path))
            } else {
                Reply::NoFolder
            }
        }
        Job::Reveal(path) => Reply::Shown(disk.reveal(&path)),
    }
}

fn thumbnail(disk: &dyn Disk, wanted: Wanted) -> Reply {
    let Wanted { key, side, video } = wanted;
    Reply::Thumbnail {
        image: disk.thumbnail(&key.path, side),
        length: video.then(|| disk.length(&key.path)).flatten(),
        key,
        side,
    }
}

pub(crate) enum Work {
    Job(Job),
    Thumbnail(Wanted),
}

/// What waits for the thread.
#[derive(Default)]
pub(crate) struct Queue {
    jobs: VecDeque<Job>,
    /// The last one is taken first.
    thumbnails: Vec<Wanted>,
    stopped: bool,
}

impl Queue {
    pub(crate) fn push(&mut self, job: Job) {
        self.jobs.push_back(job);
    }

    /// The thumbnails wanted now, the most wanted first; what was asked before is dropped.
    pub(crate) fn want(&mut self, mut wanted: Vec<Wanted>) {
        wanted.reverse();
        self.thumbnails = wanted;
    }

    pub(crate) fn next(&mut self) -> Option<Work> {
        if let Some(job) = self.jobs.pop_front() {
            return Some(Work::Job(job));
        }
        self.thumbnails.pop().map(Work::Thumbnail)
    }

    /// The window closed: what the user asked for is still done, pictures are not.
    fn stop(&mut self) {
        self.stopped = true;
        self.thumbnails.clear();
        self.jobs
            .retain(|job| !matches!(job, Job::Scan { .. } | Job::Load { .. }));
    }
}

type Shared = Arc<(Mutex<Queue>, Condvar)>;

fn lock(shared: &Shared) -> MutexGuard<'_, Queue> {
    shared.0.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) struct Worker {
    shared: Shared,
    #[cfg_attr(not(test), allow(dead_code))]
    disk: Arc<dyn Disk>,
    /// `None` in tests, which run the work on [`Worker::run_waiting`].
    thread: Option<JoinHandle<()>>,
    #[cfg_attr(not(test), allow(dead_code))]
    post: Arc<dyn Fn(Reply) + Send + Sync>,
}

impl Worker {
    pub(crate) fn new(
        disk: Arc<dyn Disk>,
        post: Arc<dyn Fn(Reply) + Send + Sync>,
        threaded: bool,
    ) -> Self {
        let shared = Shared::default();
        let thread = threaded
            .then(|| spawn(Arc::clone(&shared), Arc::clone(&disk), Arc::clone(&post)))
            .flatten();
        Self {
            shared,
            disk,
            thread,
            post,
        }
    }

    pub(crate) fn push(&self, job: Job) {
        lock(&self.shared).push(job);
        self.shared.1.notify_one();
    }

    pub(crate) fn want(&self, wanted: Vec<Wanted>) {
        lock(&self.shared).want(wanted);
        self.shared.1.notify_one();
    }

    /// Does what waits, on this thread.
    #[cfg(test)]
    pub(crate) fn run_waiting(&self) -> bool {
        let mut worked = false;
        loop {
            let work = lock(&self.shared).next();
            let Some(work) = work else {
                return worked;
            };
            worked = true;
            (self.post)(perform(self.disk.as_ref(), work));
        }
    }

    /// Stops the thread and gives its handle, to be joined when the module stops.
    pub(crate) fn stop(mut self) -> Option<JoinHandle<()>> {
        self.halt();
        self.thread.take()
    }

    fn halt(&self) {
        lock(&self.shared).stop();
        self.shared.1.notify_one();
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.halt();
    }
}

fn perform(disk: &dyn Disk, work: Work) -> Reply {
    match work {
        Work::Job(job) => execute(disk, job),
        Work::Thumbnail(wanted) => thumbnail(disk, wanted),
    }
}

fn spawn(
    shared: Shared,
    disk: Arc<dyn Disk>,
    post: Arc<dyn Fn(Reply) + Send + Sync>,
) -> Option<JoinHandle<()>> {
    let spawned = std::thread::Builder::new()
        .name("tt-library".into())
        .spawn(move || {
            loop {
                let work = {
                    let mut queue = lock(&shared);
                    loop {
                        if let Some(work) = queue.next() {
                            break Some(work);
                        }
                        if queue.stopped {
                            break None;
                        }
                        queue = shared.1.wait(queue).unwrap_or_else(PoisonError::into_inner);
                    }
                };
                let Some(work) = work else {
                    return;
                };
                // a panic in one piece of work must not end the thread
                let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    perform(disk.as_ref(), work)
                }));
                match done {
                    Ok(reply) => post(reply),
                    Err(_) => tracing::error!("a piece of work of the captures window panicked"),
                }
            }
        });
    spawned
        .map_err(|error| tracing::warn!(%error, "no thread for the captures window"))
        .ok()
}
