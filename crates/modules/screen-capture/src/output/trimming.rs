//! The trim window belongs to the output: it opens from the card of a recording and its copy
//! gets a card of its own.

use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tt_core::capture::Picture;
use tt_win::record::read::Trimmed;

use super::Inner;
use crate::record::card::Clip;
use crate::record::session::Saved;
use crate::record::text;
use crate::trim::saver::LiveCutter;
use crate::trim::trimmer::{Ended, Post, TrimCommand, TrimMessage, TrimNext, Trimmer};
use crate::trim::{TrimView, player};

const TRACKS_LEFT_OUT: &str = "Only the first sound track was copied.";

/// How long module off and quit wait for a copy that is being written.
const WAIT: Duration = Duration::from_secs(10);

/// One trim window. It stays without its window while a save has still to say how it ended.
pub(super) struct Trimming {
    /// Tells its messages from those of another.
    id: u64,
    trimmer: Trimmer,
    view: Option<TrimView>,
    clip: Clip,
    _workers: super::worker::Workers,
}

impl Trimming {
    pub(super) fn set_theme(&self, appearance: &tt_core::Appearance) {
        if let Some(view) = &self.view {
            view.set_theme(appearance);
        }
    }

    fn update(&mut self) {
        if let Some(view) = &mut self.view {
            view.update(&self.trimmer);
        }
    }
}

/// What to say when the module goes, for all the copies there were.
pub(crate) fn notice(ended: &[Ended]) -> Option<&'static str> {
    let any = |of: fn(&Ended) -> bool| ended.iter().any(of);
    if any(|e| e.unfinished) {
        Some(text::COPY_UNFINISHED)
    } else if any(|e| e.lost) {
        Some(text::COPY_NOT_SAVED)
    } else {
        any(|e| e.saved).then_some(text::COPY_SAVED)
    }
}

/// The kept picture for the copy's card.
fn thumbnail(trimming: &Trimming) -> Option<Picture> {
    let picture = trimming.trimmer.picture()?;
    let mut bgra = picture.rgba.clone();
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Picture::new(picture.width, picture.height, bgra)
}

fn copy_card(trimming: &Trimming, trimmed: Trimmed) -> Clip {
    let warnings = if trimmed.tracks_left_out {
        vec![TRACKS_LEFT_OUT]
    } else {
        Vec::new()
    };
    Clip {
        picture: thumbnail(trimming),
        place: trimming.clip.place,
        saved: Saved {
            path: trimmed.path,
            bytes: trimmed.bytes,
            duration: trimmed.end.saturating_sub(trimmed.start),
            warnings,
        },
    }
}

impl Inner {
    /// `false` when no window for this recording opened: its card then stays.
    pub(super) fn open_trim(self: &Rc<Self>, clip: &Clip) -> bool {
        {
            let mut open = self.trim.borrow_mut();
            // a save is not thrown away for another recording
            if let Some(trimming) = open.as_mut()
                && trimming.trimmer.is_saving()
            {
                trimming.trimmer.remind();
                trimming.update();
                if let Some(view) = &trimming.view {
                    view.focus();
                }
                return false;
            }
        }
        let earlier = self.trim.take();
        if let Some(earlier) = earlier {
            self.retire(earlier);
        }
        let appearance = *self.appearance.borrow();
        let weak: Weak<Self> = Rc::downgrade(self);
        let id = self.next_trim.get() + 1;
        self.next_trim.set(id);
        let mut workers = super::worker::Workers::named("tt-trim");
        let messages = weak.clone();
        let deliver = Mutex::new(workers.stream(move |message: TrimMessage| {
            if let Some(inner) = messages.upgrade() {
                inner.trim_message(id, message);
            }
        }));
        let post: Post = Arc::new(move |message| {
            (deliver.lock().unwrap_or_else(PoisonError::into_inner))(message);
        });
        let commands = weak.clone();
        let view = TrimView::new(&appearance, move |command| {
            if let Some(inner) = commands.upgrade() {
                inner.trim_command(command);
            }
        });
        let view = match view {
            Ok(view) => view,
            Err(error) => {
                tracing::warn!(%error, "no trim window");
                return false;
            }
        };
        let temp = self.options.borrow().temp.clone();
        let cutter = Arc::new(LiveCutter {
            scraps: crate::record::scraps(&temp),
        });
        let source = clip.saved.path.clone();
        let open = player::preview(source.clone(), temp, crate::trim::most(clip.place.dpi));
        let trimmer = Trimmer::new(source, open, cutter, post);
        let mut view = view;
        view.update(&trimmer);
        view.show(&appearance, clip.place);
        *self.trim.borrow_mut() = Some(Trimming {
            id,
            trimmer,
            view: Some(view),
            clip: clip.clone(),
            _workers: workers,
        });
        true
    }

    /// The window goes at once. What still saves is listened to until it has ended.
    fn retire(&self, mut trimming: Trimming) {
        trimming.view = None;
        trimming.trimmer.retire();
        if trimming.trimmer.is_pending() {
            self.closing.borrow_mut().push(trimming);
        }
    }

    fn show_copy(&self, clip: &Clip) {
        drop(self.card.take());
        self.clips.show(clip, &self.appearance.borrow());
        self.files_changed();
    }

    fn trim_message(self: &Rc<Self>, id: u64, message: TrimMessage) {
        if self.trim.borrow().as_ref().is_some_and(|t| t.id == id) {
            self.trim_step(|trimmer| trimmer.handle(message));
            return;
        }
        // of a window that is gone
        let mut closing = self.closing.borrow_mut();
        let Some(at) = closing.iter().position(|t| t.id == id) else {
            return;
        };
        let clip = match closing[at].trimmer.handle(message) {
            TrimNext::Done(trimmed) | TrimNext::Late(trimmed) => {
                Some(copy_card(&closing[at], *trimmed))
            }
            TrimNext::Stay | TrimNext::Close => None,
        };
        let over = (!closing[at].trimmer.is_pending()).then(|| closing.remove(at));
        drop(closing);
        drop(over);
        if let Some(clip) = clip {
            self.show_copy(&clip);
        }
    }

    fn trim_command(self: &Rc<Self>, command: TrimCommand) {
        self.trim_step(|trimmer| trimmer.command(command));
    }

    fn trim_step(self: &Rc<Self>, step: impl FnOnce(&mut Trimmer) -> TrimNext) {
        let mut open = self.trim.borrow_mut();
        let Some(trimming) = open.as_mut() else {
            return;
        };
        match step(&mut trimming.trimmer) {
            TrimNext::Stay => trimming.update(),
            TrimNext::Late(trimmed) => {
                trimming.update();
                let clip = copy_card(trimming, *trimmed);
                drop(open);
                self.show_copy(&clip);
            }
            TrimNext::Close => {
                let gone = open.take();
                drop(open);
                if let Some(trimming) = gone {
                    self.retire(trimming);
                }
            }
            TrimNext::Done(trimmed) => {
                let gone = open.take();
                drop(open);
                if let Some(trimming) = gone {
                    let clip = copy_card(&trimming, *trimmed);
                    // its window goes before the card shows
                    self.retire(trimming);
                    self.show_copy(&clip);
                }
            }
        }
    }

    /// Module off and quit: windows go first, then what was being saved is waited for, a
    /// bounded time. What to say.
    pub(super) fn close_trim(&self) -> Option<&'static str> {
        let open = self.trim.take();
        let mut all = self.closing.take();
        all.extend(open);
        for trimming in &mut all {
            trimming.view = None;
        }
        let until = Instant::now() + WAIT;
        let ended: Vec<Ended> = all.iter_mut().map(|t| t.trimmer.end(until)).collect();
        notice(&ended)
    }
}
