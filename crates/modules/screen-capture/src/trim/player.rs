//! The preview of a recording on one thread: it opens, decodes and drops it there.
//!
//! Requests are not queued: only the newest position counts, and steps add up. Nothing is
//! decoded and the thread sleeps while nothing is asked for and nothing plays.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use tt_win::record::read::{Info, Picture, Preview, ReadError};

/// Pictures along the timeline.
pub(crate) const THUMBS: usize = 12;
/// Height of one, in pixels.
const THUMB_HEIGHT: u32 = 96;
/// Playback that is further behind than this jumps.
const BEHIND: Duration = Duration::from_millis(150);
/// More steps than this at once are a jump of this many.
const MOST_STEPS: i32 = 8;

/// An open recording, as `Preview` is.
pub(crate) trait Reel {
    fn info(&self) -> Info;
    fn at(&mut self, at: Duration, cancel: &AtomicBool) -> Result<Picture, ReadError>;
    fn next(&mut self, cancel: &AtomicBool) -> Result<Option<Picture>, ReadError>;
    fn previous(&mut self, cancel: &AtomicBool) -> Result<Option<Picture>, ReadError>;
}

impl Reel for Preview {
    fn info(&self) -> Info {
        Preview::info(self).clone()
    }

    fn at(&mut self, at: Duration, cancel: &AtomicBool) -> Result<Picture, ReadError> {
        Preview::at(self, at, cancel)
    }

    fn next(&mut self, cancel: &AtomicBool) -> Result<Option<Picture>, ReadError> {
        Preview::next(self, cancel)
    }

    fn previous(&mut self, cancel: &AtomicBool) -> Result<Option<Picture>, ReadError> {
        Preview::previous(self, cancel)
    }
}

/// Opens the recording, on the player's thread.
pub(crate) type Open =
    Box<dyn FnOnce(&AtomicBool) -> Result<Box<dyn Reel>, ReadError> + Send + 'static>;

/// The real preview of `path`, with pictures at most `most` large.
pub(crate) fn preview(path: PathBuf, temp: PathBuf, most: (u32, u32)) -> Open {
    Box::new(move |cancel| {
        let preview = Preview::open(Path::new(&path), &temp, most, cancel)?;
        Ok(Box::new(preview) as Box<dyn Reel>)
    })
}

pub(crate) enum PlayerEvent {
    Opened(Box<Info>),
    /// A new picture waits in [`Player::picture`].
    Picture,
    Thumb(usize, Picture),
    /// Playback reached the end.
    Stopped,
    Failed(ReadError),
}

pub(crate) type Post = Box<dyn Fn(PlayerEvent) + Send>;

#[derive(Default)]
struct Mail {
    seek: Option<Duration>,
    steps: i32,
    /// From, to.
    play: Option<(Duration, Duration)>,
    pause: bool,
    quit: bool,
}

impl Mail {
    fn empty(&self) -> bool {
        self.seek.is_none() && self.steps == 0 && self.play.is_none() && !self.pause && !self.quit
    }
}

#[derive(Default)]
struct Shared {
    mail: Mutex<Mail>,
    arrived: Condvar,
    /// The newest picture that was not taken yet.
    picture: Mutex<Option<Picture>>,
    cancel: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The thread. Dropping it asks it to close the recording and end; nobody waits for that,
/// so that a call into Windows that takes long never holds up the window.
pub(crate) struct Player {
    shared: Arc<Shared>,
}

impl Player {
    pub(crate) fn start(open: Open, post: Post) -> Self {
        let shared = Arc::new(Shared::default());
        let theirs = shared.clone();
        let spawned = thread::Builder::new()
            .name("tt-trim-preview".into())
            .spawn(move || run(&theirs, open, &post));
        if let Err(error) = spawned {
            tracing::error!(%error, "no thread for the preview");
        }
        Self { shared }
    }

    fn send(&self, change: impl FnOnce(&mut Mail)) {
        change(&mut lock(&self.shared.mail));
        self.shared.arrived.notify_one();
    }

    pub(crate) fn seek(&self, at: Duration) {
        self.send(|mail| {
            mail.seek = Some(at);
            mail.steps = 0;
            mail.play = None;
            mail.pause = true;
        });
    }

    pub(crate) fn step(&self, frames: i32) {
        self.send(|mail| {
            mail.steps = (mail.steps + frames).clamp(-MOST_STEPS, MOST_STEPS);
            mail.play = None;
            mail.pause = true;
        });
    }

    pub(crate) fn play(&self, from: Duration, to: Duration) {
        self.send(|mail| {
            mail.play = Some((from, to));
            mail.pause = false;
        });
    }

    pub(crate) fn pause(&self) {
        self.send(|mail| {
            mail.play = None;
            mail.pause = true;
        });
    }

    pub(crate) fn picture(&self) -> Option<Picture> {
        lock(&self.shared.picture).take()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.cancel.store(true, SeqCst);
        self.send(|mail| mail.quit = true);
    }
}

/// A playback: the clock it follows and the picture that is not due yet.
struct Playing {
    since: Instant,
    from: Duration,
    to: Duration,
    next: Option<Picture>,
}

struct Projector<'a> {
    shared: &'a Shared,
    post: &'a Post,
    reel: Box<dyn Reel>,
    /// The time of the picture on screen.
    at: Duration,
    /// The reel stands there; not after a thumbnail.
    aligned: bool,
    playing: Option<Playing>,
}

impl Projector<'_> {
    fn show(&mut self, picture: Picture) {
        self.at = picture.time;
        let waiting = lock(&self.shared.picture).replace(picture);
        // one message is enough for whatever is newest when it is read
        if waiting.is_none() {
            (self.post)(PlayerEvent::Picture);
        }
    }

    fn seek(&mut self, at: Duration) -> Result<(), ReadError> {
        let picture = self.reel.at(at, &self.shared.cancel)?;
        self.aligned = true;
        self.show(picture);
        Ok(())
    }

    fn step(&mut self, frames: i32) -> Result<(), ReadError> {
        if !std::mem::replace(&mut self.aligned, true) {
            self.reel.at(self.at, &self.shared.cancel)?;
        }
        let mut last = None;
        for _ in 0..frames.unsigned_abs() {
            let picture = if frames > 0 {
                self.reel.next(&self.shared.cancel)?
            } else {
                self.reel.previous(&self.shared.cancel)?
            };
            match picture {
                Some(picture) => last = Some(picture),
                None => break,
            }
        }
        if let Some(picture) = last {
            self.show(picture);
        }
        Ok(())
    }

    fn play(&mut self, from: Duration, to: Duration) -> Result<(), ReadError> {
        self.seek(from)?;
        self.playing = Some(Playing {
            since: Instant::now(),
            from: self.at,
            to,
            next: None,
        });
        Ok(())
    }

    /// Shows what is due. How long until there is more to do.
    fn advance(&mut self) -> Result<Duration, ReadError> {
        let Some(mut playing) = self.playing.take() else {
            return Ok(Duration::ZERO);
        };
        let elapsed = playing.since.elapsed();
        if playing.next.is_none() {
            let now = playing.from + elapsed;
            let next = self.reel.next(&self.shared.cancel)?;
            playing.next = match next {
                // decoding cannot keep up: jump to where the clock is
                Some(picture) if picture.time + BEHIND < now && now < playing.to => {
                    Some(self.reel.at(now, &self.shared.cancel)?)
                }
                next => next,
            };
        }
        let next = playing.next.take().filter(|p| p.time < playing.to);
        let time = next.as_ref().map_or(playing.to, |p| p.time);
        let wait = time
            .saturating_sub(playing.from)
            .saturating_sub(playing.since.elapsed());
        if !wait.is_zero() {
            playing.next = next;
            self.playing = Some(playing);
            return Ok(wait);
        }
        match next {
            Some(picture) => {
                self.show(picture);
                self.playing = Some(playing);
            }
            None => (self.post)(PlayerEvent::Stopped),
        }
        Ok(Duration::ZERO)
    }

    /// A small picture that cannot be read leaves a gap in the strip, nothing more.
    fn thumb(&mut self, index: usize, duration: Duration) {
        let part = (index as f64 + 0.5) / THUMBS as f64;
        self.aligned = false;
        match self.reel.at(duration.mul_f64(part), &self.shared.cancel) {
            Ok(picture) => {
                (self.post)(PlayerEvent::Thumb(index, shrink(&picture, THUMB_HEIGHT)));
            }
            Err(error) => tracing::debug!(%error, "a thumbnail was not read"),
        }
    }
}

/// The average of whole blocks of pixels; never larger than it was.
pub(crate) fn shrink(picture: &Picture, height: u32) -> Picture {
    let by = (picture.height / height.max(1)).max(1) as usize;
    let (from_width, width, rows) = (
        picture.width as usize,
        (picture.width as usize / by).max(1),
        (picture.height as usize / by).max(1),
    );
    let mut rgba = Vec::with_capacity(width * rows * 4);
    for row in 0..rows {
        for column in 0..width {
            let mut sum = [0_u32; 4];
            let mut count = 0;
            for y in row * by..((row + 1) * by).min(picture.height as usize) {
                for x in column * by..((column + 1) * by).min(from_width) {
                    let at = (y * from_width + x) * 4;
                    if let Some(pixel) = picture.rgba.get(at..at + 4) {
                        for (total, value) in sum.iter_mut().zip(pixel) {
                            *total += u32::from(*value);
                        }
                        count += 1;
                    }
                }
            }
            rgba.extend(sum.map(|total| (total / count.max(1)) as u8));
        }
    }
    Picture {
        time: picture.time,
        width: width as u32,
        height: rows as u32,
        rgba,
    }
}

fn run(shared: &Shared, open: Open, post: &Post) {
    let opened = open(&shared.cancel).and_then(|mut reel| {
        let first = reel.at(Duration::ZERO, &shared.cancel)?;
        Ok((reel, first))
    });
    let (reel, first) = match opened {
        Ok(opened) => opened,
        Err(error) => return post(PlayerEvent::Failed(error)),
    };
    let info = reel.info();
    let duration = info.duration;
    post(PlayerEvent::Opened(Box::new(info)));
    let mut projector = Projector {
        shared,
        post,
        reel,
        at: Duration::ZERO,
        aligned: true,
        playing: None,
    };
    projector.show(first);
    let mut thumbs = 0;
    let mut wait = Duration::ZERO;
    loop {
        let mail = {
            let mut mail = lock(&shared.mail);
            // sleeps until asked, or until the next picture of a playback is due
            if projector.playing.is_some() {
                if !wait.is_zero() {
                    mail = shared
                        .arrived
                        .wait_timeout_while(mail, wait, |mail| mail.empty())
                        .unwrap_or_else(PoisonError::into_inner)
                        .0;
                }
            } else if thumbs >= THUMBS {
                mail = shared
                    .arrived
                    .wait_while(mail, |mail| mail.empty())
                    .unwrap_or_else(PoisonError::into_inner);
            }
            std::mem::take(&mut *mail)
        };
        if mail.quit {
            return;
        }
        if mail.pause {
            projector.playing = None;
        }
        wait = Duration::ZERO;
        let done = if let Some((from, to)) = mail.play {
            projector.play(from, to)
        } else if mail.seek.is_some() || mail.steps != 0 {
            mail.seek
                .map_or(Ok(()), |at| projector.seek(at))
                .and_then(|()| projector.step(mail.steps))
        } else if projector.playing.is_some() {
            projector.advance().map(|next| wait = next)
        } else if thumbs < THUMBS {
            thumbs += 1;
            projector.thumb(thumbs - 1, duration);
            Ok(())
        } else {
            Ok(())
        };
        if let Err(error) = done {
            if shared.cancel.load(SeqCst) {
                return;
            }
            projector.playing = None;
            post(PlayerEvent::Failed(error));
        }
    }
}
