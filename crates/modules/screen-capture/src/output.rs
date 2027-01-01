//! What happens after a capture: copy, save, the card and the preview.
//!
//! The flow owns one [`After`] while the module runs. It calls [`After::finish`] with every
//! finished capture, [`After::open_card`] for "Open the last capture card", and drops it on
//! "off" and quit, which closes every window and frees the picture.

mod extras;
mod jobs;
mod library;
pub(crate) mod resample;
mod trimming;
#[cfg(test)]
pub(crate) use trimming::notice as trim_notice;
mod worker;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use slint::ComponentHandle;
use tt_core::Appearance;
use tt_core::capture::document::Document;
use tt_core::capture::stitch::Warnings;
use tt_win::file_dialog::{self, Dialog, Filter, Request, SaveTarget};
use tt_win::image_clip::{self, Copied};

use jobs::{Copier, Job, Report, SaveTo};
pub(crate) use jobs::{Failure, flattened};
pub(crate) use worker::Workers;
#[cfg(test)]
pub(crate) use worker::pump;

use crate::annotate::Prefs;
use crate::card::{self, Card, CardEvent, Face, Outcome};
use crate::ocr::Reading;
use crate::pin::Budget;
use crate::preview::{Preview, PreviewEvent, size_text};
use crate::record::card::{Clip, Shelf};
use crate::shot::Shot;

/// The card's picture, in logical pixels.
const THUMBNAIL: (u32, u32) = (254, 142);
const COPIED: &str = "Copied to the clipboard";

/// The settings and folders the output needs.
#[derive(Clone, Debug, Default)]
pub(crate) struct Options {
    /// `screenshots_folder`; empty for the default.
    pub screenshots_folder: String,
    /// `recordings_folder`; empty for the default.
    pub recordings_folder: String,
    pub show_card: bool,
    pub auto_save: bool,
    /// `AppPaths::capture_temp_dir()`, for files made only to be dragged.
    pub temp: PathBuf,
    /// `ocr_language`; empty for the first of the user's languages.
    pub ocr_language: String,
    /// The folder of the downloaded text engine.
    pub ocr_root: PathBuf,
}

/// How the user finished the capture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Finish {
    /// `Enter`, double click, `Done` of a scrolling capture: clipboard, then the card.
    Copy,
    /// `Ctrl+S`: a file, then the card.
    Save,
    /// `Edit` or `Preview` without copying: the preview window at once.
    Preview,
    /// `P`: the picture stays on screen.
    Pin,
    /// `T`: its QR code or text is read.
    Read,
}

/// The warnings of a scrolling capture, in the spec's words.
pub(crate) fn warning_texts(warnings: Warnings) -> Vec<&'static str> {
    [
        (warnings.lost, "Matching was lost along the way."),
        (
            warnings.repeats,
            "The page repeats itself; check the result.",
        ),
        (warnings.images_missing, "Some images may not have loaded."),
        (
            warnings.unconfirmed,
            "Nothing but the picture confirmed these joins.",
        ),
    ]
    .into_iter()
    .filter_map(|(raised, text)| raised.then_some(text))
    .collect()
}

#[cfg(not(test))]
fn copy_to_clipboard(picture: &tt_core::capture::Picture) -> Result<Copied, image_clip::CopyError> {
    image_clip::copy(picture, tt_win::clipboard::Retention::Normal)
}

/// A test must never reach the real clipboard.
#[cfg(test)]
fn stand_in(_: &tt_core::capture::Picture) -> Result<Copied, image_clip::CopyError> {
    Ok(Copied::PngAndBitmap)
}

/// What the outputs of a capture have in common.
struct Held {
    shot: Shot,
    outcome: Outcome,
    thumbnail: Option<slint::Image>,
    /// The drawings an output already has.
    output: Document,
    /// A file made for dragging.
    drag: Option<PathBuf>,
    /// An output is being made.
    busy: bool,
    /// What was asked for meanwhile, to make when it is done.
    queued: Option<Wanted>,
    /// Why something was not done, for the card.
    notice: Option<&'static str>,
    /// A file opened from the captures window: it is never written over.
    original: Option<PathBuf>,
}

impl Held {
    fn new(shot: Shot) -> Self {
        Self {
            output: shot.document.clone(),
            outcome: Outcome {
                saved: shot.saved.is_some(),
                ..Outcome::default()
            },
            shot,
            thumbnail: None,
            drag: None,
            busy: false,
            queued: None,
            notice: None,
            original: None,
        }
    }

    fn face(&mut self) -> Face {
        let (width, height) = self.shot.document.output_size();
        let size = self.thumbnail_size();
        // From the flattened picture: the card must not show what a drawing hides.
        let thumbnail = self.thumbnail.get_or_insert_with(|| {
            jobs::flattened(&self.shot)
                .ok()
                .and_then(|flat| resample::thumbnail(&flat, size.0, size.1))
                .map(|p| resample::image(p.width(), p.height(), p.bgra()))
                .unwrap_or_default()
        });
        let places = self.shot.marks.len();
        let mut content = card::content(self.outcome);
        if let Some(notice) = self.notice {
            notice.clone_into(&mut content.error);
        }
        Face {
            content,
            long: self.shot.long,
            size: size_text(width, height),
            warnings: warning_texts(self.shot.warnings),
            check: match places {
                0 => String::new(),
                1 => "Check 1 place".to_owned(),
                n => format!("Check {n} places"),
            },
            thumbnail: thumbnail.clone(),
        }
    }

    fn thumbnail_size(&self) -> (u32, u32) {
        let scale = self.shot.place.dpi as f32 / 96.0;
        let px = |logical: u32| (logical as f32 * scale).round() as u32;
        (px(THUMBNAIL.0), px(THUMBNAIL.1))
    }
}

type Shared = Rc<RefCell<Held>>;

/// What one output was asked to do.
#[derive(Debug)]
struct Wanted {
    copy: bool,
    save: SaveTo,
    /// Show the card when done, even with `show_card` off if something failed.
    card: bool,
}

impl Wanted {
    /// Two requests as one: a copy and a save both happen, the later place to save wins.
    fn and(self, later: Self) -> Self {
        Self {
            copy: self.copy || later.copy,
            save: match later.save {
                SaveTo::Nowhere => self.save,
                save => save,
            },
            card: self.card || later.card,
        }
    }
}

struct Inner {
    options: RefCell<Options>,
    appearance: RefCell<Appearance>,
    copier: Copier,
    /// The last capture: what the card holds.
    last: RefCell<Option<Shared>>,
    card: RefCell<Option<Card>>,
    /// The card of the last recording.
    clips: Shelf,
    trim: RefCell<Option<trimming::Trimming>>,
    /// Trim windows that are gone while their save has not ended.
    closing: RefCell<Vec<trimming::Trimming>>,
    next_trim: Cell<u64>,
    /// The preview and the capture it shows.
    preview: RefCell<Option<(Preview, Shared)>>,
    dialog: RefCell<Option<Dialog>>,
    /// The tool, colour and width of the preview, in memory only.
    prefs: RefCell<Prefs>,
    workers: RefCell<Workers>,
    /// What the pinned pictures hold together.
    budget: Budget,
    pins: RefCell<Vec<extras::Pinned>>,
    next_pin: Cell<u64>,
    reading: Reading,
    open_settings: RefCell<Rc<dyn Fn()>>,
    captures: library::Captures,
}

pub(crate) struct After(Rc<Inner>);

impl After {
    pub(crate) fn new(options: Options, appearance: Appearance) -> Self {
        #[cfg(not(test))]
        let copier: Copier = copy_to_clipboard;
        #[cfg(test)]
        let copier: Copier = stand_in;
        let mut workers = Workers::default();
        let temp = options.temp.clone();
        if !temp.as_os_str().is_empty() {
            // acts once per process
            workers.run(move || tt_win::drag::temp::clean_at_start(&temp), |_| {});
        }
        let reading = Reading::new(options.ocr_root.clone(), appearance);
        reading.set_language(&options.ocr_language);
        let inner = Rc::new(Inner {
            options: RefCell::new(options),
            appearance: RefCell::new(appearance),
            copier,
            last: RefCell::default(),
            card: RefCell::default(),
            clips: Shelf::default(),
            trim: RefCell::default(),
            closing: RefCell::default(),
            next_trim: Cell::new(0),
            preview: RefCell::default(),
            dialog: RefCell::default(),
            prefs: RefCell::default(),
            workers: RefCell::new(workers),
            budget: Budget::default(),
            pins: RefCell::default(),
            next_pin: Cell::new(0),
            reading,
            open_settings: RefCell::new(Rc::new(|| {})),
            captures: library::Captures::default(),
        });
        let weak = Rc::downgrade(&inner);
        inner
            .clips
            .on_trim(move |clip| weak.upgrade().is_some_and(|inner| inner.open_trim(&clip)));
        let weak = Rc::downgrade(&inner);
        crate::stack::follow(move || {
            let Some(inner) = weak.upgrade() else {
                return;
            };
            inner.clips.replace();
            if let Ok(card) = inner.card.try_borrow()
                && let Some(card) = card.as_ref()
            {
                card.replace();
            }
        });
        Self(inner)
    }

    /// A capture is finished. The new one replaces the card.
    pub(crate) fn finish(&self, shot: Shot, finish: Finish) {
        let inner = &self.0;
        let held = Rc::new(RefCell::new(Held::new(shot)));
        drop(inner.card.take());
        inner.clips.clear();
        *inner.last.borrow_mut() = Some(Rc::clone(&held));
        let (auto_save, setting) = {
            let options = inner.options.borrow();
            (options.auto_save, options.screenshots_folder.clone())
        };
        let folder = |wanted: bool| {
            if wanted {
                SaveTo::Folder { setting }
            } else {
                SaveTo::Nowhere
            }
        };
        match finish {
            Finish::Copy => inner.start(
                &held,
                Wanted {
                    copy: true,
                    save: folder(auto_save),
                    card: true,
                },
            ),
            Finish::Save => inner.start(
                &held,
                Wanted {
                    copy: false,
                    save: folder(true),
                    card: true,
                },
            ),
            Finish::Preview => {
                not_output(&held);
                inner.open_preview(&held);
            }
            Finish::Pin => {
                not_output(&held);
                if let Err(refused) = inner.pin(&held, extras::Asked::Overlay) {
                    held.borrow_mut().notice = Some(refused.text());
                    inner.show_card(&held);
                }
            }
            Finish::Read => {
                not_output(&held);
                let from = held.borrow().shot.at;
                inner.read_held(&held, from);
            }
        }
    }

    /// Module off and quit. What to say about a copy that was being saved.
    pub(crate) fn close_trim(&self) -> Option<&'static str> {
        self.0.close_trim()
    }

    /// A recording was saved: its card takes the place of the capture card.
    pub(crate) fn recorded(&self, clip: &Clip) {
        let inner = &self.0;
        drop(inner.card.take());
        inner.clips.show(clip, &inner.appearance.borrow());
        inner.files_changed();
    }

    /// "Open the last capture card": the card comes back, with the keyboard.
    pub(crate) fn open_card(&self) {
        let inner = &self.0;
        let Some(held) = inner.last.borrow().clone() else {
            return;
        };
        inner.show_card(&held);
        if let Some(card) = inner.card.borrow_mut().as_mut() {
            card.focus();
        }
    }

    pub(crate) fn on_open_settings(&self, open: impl Fn() + 'static) {
        *self.0.open_settings.borrow_mut() = Rc::new(open);
    }

    pub(crate) fn set_options(&self, options: Options) {
        self.0.reading.set_language(&options.ocr_language);
        *self.0.options.borrow_mut() = options;
        self.0.library_settings();
    }

    pub(crate) fn set_appearance(&self, appearance: Appearance) {
        if let Some(trimming) = self.0.trim.borrow().as_ref() {
            trimming.set_theme(&appearance);
        }
        if let Some(card) = self.0.card.borrow().as_ref() {
            card.set_theme(&appearance);
        }
        self.0.clips.set_theme(&appearance);
        if let Some((preview, _)) = self.0.preview.borrow().as_ref() {
            preview.set_theme(&appearance);
            preview.refresh();
        }
        *self.0.appearance.borrow_mut() = appearance;
        if let Some(library) = self.0.captures.window.borrow().as_ref() {
            library.set_theme(&appearance);
        }
        extras::theme(&self.0, appearance);
    }
}

impl Drop for After {
    /// "Off" and quit: every window goes and the pictures are freed.
    fn drop(&mut self) {
        if let Some(dialog) = self.0.dialog.take() {
            dialog.close();
        }
        self.0.reading.shutdown();
        // nothing left to do when `close_trim` was asked before
        self.0.close_trim();
        self.0.captures.end();
        drop(self.0.pins.take());
        drop(self.0.card.take());
        self.0.clips.clear();
        drop(self.0.preview.take());
        drop(self.0.last.take());
        // joins the threads and forgets what was waiting
        drop(self.0.workers.take());
    }
}

impl Inner {
    /// Makes the outputs of `held` on a worker.
    fn start(self: &Rc<Self>, held: &Shared, wanted: Wanted) {
        let job = {
            let mut held = held.borrow_mut();
            if held.busy {
                held.queued = Some(match held.queued.take() {
                    Some(earlier) => earlier.and(wanted),
                    None => wanted,
                });
                return;
            }
            held.busy = true;
            held.notice = None;
            Job {
                shot: held.shot.clone(),
                copy: wanted.copy.then_some(self.copier),
                save: wanted.save,
                thumbnail: held.thumbnail_size(),
            }
        };
        let output = job.shot.document.clone();
        let weak = Rc::downgrade(self);
        let held = Rc::clone(held);
        let card = wanted.card;
        self.workers.borrow_mut().run(
            move || jobs::run(job),
            move |report| {
                if let Some(inner) = weak.upgrade() {
                    inner.done(&held, report, output, card);
                }
            },
        );
    }

    fn done(self: &Rc<Self>, held: &Shared, report: Report, output: Document, card: bool) {
        let saved_now = matches!(report.save, Some(Ok(_)));
        let status = {
            let mut held = held.borrow_mut();
            held.busy = false;
            let Report {
                copy,
                save,
                thumbnail,
            } = report;
            if let Some(thumbnail) = thumbnail {
                held.thumbnail = Some(resample::image(
                    thumbnail.width(),
                    thumbnail.height(),
                    thumbnail.bgra(),
                ));
            }
            let mut status = None;
            match copy {
                Some(Ok(copied)) => {
                    held.outcome.copied = Some(copied);
                    held.outcome.copy_failed = None;
                    held.output = output.clone();
                    status = Some(match copied {
                        Copied::PngOnly => (card::content(held.outcome).note, false),
                        Copied::PngAndBitmap => (COPIED.to_owned(), false),
                    });
                }
                Some(Err(failure)) => {
                    held.outcome.copy_failed = Some(failure);
                    status = Some((card::copy_message(failure).to_owned(), true));
                }
                None => {}
            }
            match save {
                Some(Ok(path)) => {
                    held.shot.saved = Some(path);
                    held.outcome.saved = true;
                    held.outcome.save_failed = None;
                    held.output = output;
                    status.get_or_insert_with(|| ("Saved".to_owned(), false));
                }
                Some(Err(failure)) => {
                    held.outcome.save_failed = Some(failure);
                    status = Some((card::save_message(failure).to_owned(), true));
                }
                None => {}
            }
            status
        };
        if let Some((text, error)) = &status {
            // the pin is narrow: one word when it went well
            let short = if *error {
                text.as_str()
            } else if text == COPIED {
                "Copied"
            } else {
                text.as_str()
            };
            self.tell_pin(held, short, *error);
        }
        let failed = {
            let outcome = held.borrow().outcome;
            outcome.copy_failed.is_some() || outcome.save_failed.is_some()
        };
        if saved_now {
            self.files_changed();
        }
        // the edit window may be closed by now: the captures window says what went wrong
        if failed
            && held.borrow().original.is_some()
            && let Some((text, true)) = &status
        {
            self.library_toast(text);
        }
        if let Some((preview, shown)) = self.preview.borrow().as_ref()
            && Rc::ptr_eq(shown, held)
        {
            if let Some((text, error)) = &status {
                preview.set_status(text, *error);
            }
            preview.saved_as(&held.borrow().output);
        }
        let queued = held.borrow_mut().queued.take();
        if let Some(wanted) = queued {
            self.start(held, wanted);
        }
        let is_last = self
            .last
            .borrow()
            .as_ref()
            .is_some_and(|last| Rc::ptr_eq(last, held));
        if !is_last {
            return;
        }
        let shown = self.card.borrow().is_some();
        if shown || (card && (self.options.borrow().show_card || failed)) {
            self.show_card(held);
        }
    }

    /// Shows the card for `held`, or brings the one on screen up to date.
    fn show_card(self: &Rc<Self>, held: &Shared) {
        let face = held.borrow_mut().face();
        let mut card = self.card.borrow_mut();
        if let Some(card) = card.as_ref() {
            card.update(face);
            card.replace();
            card.restart();
            return;
        }
        let place = held.borrow().shot.place;
        let weak = Rc::downgrade(self);
        let made = Card::new(place, &self.appearance.borrow(), move |event| {
            if let Some(inner) = weak.upgrade() {
                inner.card_event(event);
            }
        })
        .and_then(|made| {
            made.update(face);
            made.show()?;
            Ok(made)
        });
        match made {
            Ok(made) => *card = Some(made),
            Err(error) => tracing::error!(%error, "the capture card could not be shown"),
        }
    }

    fn card_event(self: &Rc<Self>, event: CardEvent) {
        let Some(held) = self.last.borrow().clone() else {
            return;
        };
        match event {
            CardEvent::Copy => self.copy(&held),
            CardEvent::Save => self.save(&held),
            CardEvent::ChooseFolder => self.save_as(&held),
            CardEvent::Preview => {
                drop(self.card.take());
                self.open_preview(&held);
            }
            CardEvent::Pin => self.pin_from_card(&held),
            CardEvent::Dismiss | CardEvent::Expired => drop(self.card.take()),
        }
    }

    fn preview_event(self: &Rc<Self>, event: PreviewEvent) {
        let Some(held) = self.preview.borrow().as_ref().map(|(_, h)| Rc::clone(h)) else {
            return;
        };
        match event {
            PreviewEvent::Copy => {
                self.take_drawings(&held);
                self.copy(&held);
            }
            PreviewEvent::Save => {
                self.take_drawings(&held);
                self.save(&held);
            }
            PreviewEvent::Drag => {
                self.take_drawings(&held);
                if let Some((preview, _)) = self.preview.borrow().as_ref() {
                    let window = preview.slint_window();
                    drop_on_target(self, &held, preview.handle(), move || release(&window));
                }
            }
            PreviewEvent::Pin => {
                self.take_drawings(&held);
                self.pin_from_preview(&held);
            }
            PreviewEvent::Read => {
                self.take_drawings(&held);
                self.read_held(&held, None);
            }
            PreviewEvent::OpenSettings => (self.open_settings.borrow())(),
            PreviewEvent::Close => self.close_preview(),
            PreviewEvent::Discard => {
                self.close_preview();
                let mut held = held.borrow_mut();
                held.shot.document = held.output.clone();
            }
        }
    }

    /// The preview's crop and drawings become the capture's, before an output is made of it.
    fn take_drawings(&self, held: &Shared) {
        let preview = self.preview.borrow();
        let Some((preview, shown)) = preview.as_ref() else {
            return;
        };
        if !Rc::ptr_eq(shown, held) {
            return;
        }
        let document = preview.document();
        let mut held = held.borrow_mut();
        if !same(&held.shot.document, &document) {
            // a file made for dragging shows the old ones
            held.drag = None;
            held.shot.document = document;
        }
    }

    fn close_preview(&self) {
        if let Some((preview, _)) = self.preview.take() {
            *self.prefs.borrow_mut() = preview.prefs();
        }
    }

    /// Where a save of `held` goes.
    fn save_target(&self, held: &Shared) -> SaveTo {
        match &held.borrow().original {
            Some(original) => SaveTo::Beside(original.clone()),
            None => SaveTo::Folder {
                setting: self.options.borrow().screenshots_folder.clone(),
            },
        }
    }

    fn copy(self: &Rc<Self>, held: &Shared) {
        let auto_save = self.options.borrow().auto_save;
        // an opened file that nothing was changed in needs no second file
        let unchanged = {
            let held = held.borrow();
            held.original.is_some() && held.shot.saved.is_none() && !jobs::changed(&held.shot)
        };
        // an auto-saved file is replaced after an edit
        let save = if auto_save && !unchanged {
            self.save_target(held)
        } else {
            SaveTo::Nowhere
        };
        self.start(
            held,
            Wanted {
                copy: true,
                save,
                card: false,
            },
        );
    }

    fn save(self: &Rc<Self>, held: &Shared) {
        let save = self.save_target(held);
        self.start(
            held,
            Wanted {
                copy: false,
                save,
                card: false,
            },
        );
    }

    /// The Windows save dialog, then a save to where it says.
    fn save_as(self: &Rc<Self>, held: &Shared) {
        let request = Request {
            filters: vec![Filter {
                name: "PNG picture".to_owned(),
                pattern: "*.png".to_owned(),
            }],
            file_name: jobs::name_of(&held.borrow().shot),
            default_extension: "png".to_owned(),
        };
        let owner = self.card.borrow().as_ref().and_then(|card| {
            card.hold(true);
            card.handle()
        });
        let weak: Weak<Self> = Rc::downgrade(self);
        let held = Rc::clone(held);
        let send = self.workers.borrow_mut().sender(move |chosen| {
            let Some(inner) = weak.upgrade() else {
                return;
            };
            inner.dialog.take();
            if let Some(card) = inner.card.borrow().as_ref() {
                card.hold(false);
            }
            if let Some(target) = chosen {
                inner.save_to(&held, target);
            }
        });
        // tests open no dialog
        if cfg!(test) {
            send(None::<SaveTarget>);
            return;
        }
        let opened = file_dialog::save(owner.unwrap_or(0), request, move |chosen| {
            send(chosen.unwrap_or_else(|error| {
                tracing::warn!(%error, "the save dialog failed");
                None
            }));
        });
        match opened {
            Ok(dialog) => *self.dialog.borrow_mut() = Some(dialog),
            Err(error) => tracing::warn!(%error, "the save dialog did not open"),
        }
    }

    fn save_to(self: &Rc<Self>, held: &Shared, target: SaveTarget) {
        self.start(
            held,
            Wanted {
                copy: false,
                save: SaveTo::Chosen(target),
                card: false,
            },
        );
    }

    /// Opens the preview of `held`, or focuses the one that shows it. One with unsaved drawings
    /// of another capture stays.
    fn open_preview(self: &Rc<Self>, held: &Shared) {
        if let Some((preview, shown)) = self.preview.borrow().as_ref()
            && (Rc::ptr_eq(shown, held) || preview.is_unsaved())
        {
            preview.focus();
            return;
        }
        self.close_preview();
        let weak = Rc::downgrade(self);
        let appearance = *self.appearance.borrow();
        let prefs = *self.prefs.borrow();
        let shot = held.borrow().shot.clone();
        let made = Preview::new(shot, &appearance, prefs, move |event| {
            if let Some(inner) = weak.upgrade() {
                inner.preview_event(event);
            }
        })
        .and_then(|preview| {
            preview.show(&appearance)?;
            Ok(preview)
        });
        match made {
            Ok(preview) => {
                preview.saved_as(&held.borrow().output);
                if held.borrow().outcome.copied.is_some() {
                    preview.set_status(COPIED, false);
                }
                *self.preview.borrow_mut() = Some((preview, Rc::clone(held)));
            }
            Err(error) => tracing::error!(%error, "the capture preview could not be shown"),
        }
    }
}

/// Drawn on the overlay and in no output yet: closing a preview has to ask.
fn not_output(held: &Shared) {
    let mut held = held.borrow_mut();
    let document = &held.shot.document;
    let (picture, scale) = (document.picture(), document.scale());
    let crop = document.crop();
    if let Some(plain) = Document::opened_on(picture.width, picture.height, scale, crop) {
        held.output = plain;
    }
}

/// Drawings, a crop or a size that no output has.
fn unsaved(held: &Held) -> bool {
    !same(&held.shot.document, &held.output)
}

/// The same crop, size and drawings, whatever their history.
pub(crate) fn same(a: &Document, b: &Document) -> bool {
    a.annotations() == b.annotations() && a.crop() == b.crop() && a.output_size() == b.output_size()
}

/// The drag loop takes the button's release: tell Slint, or the press stays.
fn release<T: ComponentHandle + 'static>(window: &slint::Weak<T>) {
    let _ = window.upgrade_in_event_loop(|window| {
        let window = window.window();
        window.dispatch_event(slint::platform::WindowEvent::PointerReleased {
            position: slint::LogicalPosition::new(-1.0, -1.0),
            button: slint::platform::PointerEventButton::Left,
        });
        window.dispatch_event(slint::platform::WindowEvent::PointerExited);
    });
}

/// Starts the OLE drag of the capture's file: the saved one, else one in the temporary folder,
/// made first.
fn drop_on_target(
    inner: &Rc<Inner>,
    held: &Shared,
    source: Option<isize>,
    after: impl FnOnce() + Send + 'static,
) {
    let Some(source) = source else {
        return;
    };
    let ready = {
        let held = held.borrow();
        let current = !unsaved(&held);
        held.shot
            .saved
            .clone()
            .filter(|_| current)
            .or_else(|| held.drag.clone().filter(|_| current))
            // the opened file, while nothing was changed in it
            .or_else(|| {
                let untouched = held.shot.saved.is_none() && !jobs::changed(&held.shot);
                held.original.clone().filter(|_| untouched)
            })
    };
    let drag = move |path: PathBuf| {
        let started = tt_win::drag::start(path, source, move |outcome| {
            if let Err(error) = outcome {
                tracing::debug!(%error, "a capture was not dragged");
            }
            after();
        });
        if let Err(error) = started {
            tracing::warn!(%error, "no drag");
        }
    };
    if let Some(path) = ready {
        drag(path);
        return;
    }
    let shot = held.borrow().shot.clone();
    let temp = inner.options.borrow().temp.clone();
    let held = Rc::clone(held);
    inner.workers.borrow_mut().run(
        move || jobs::drag_file(&shot, temp),
        move |file| {
            if let Ok(path) = file {
                held.borrow_mut().drag = Some(path.clone());
                drag(path);
            }
        },
    );
}

#[cfg(test)]
mod render_tests;
#[cfg(test)]
mod tests;
