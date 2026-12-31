//! "Read text or QR code": the panel beside the picture. All reading and downloading runs on
//! threads named `tt-ocr`. Closing the panel cancels its reading; a download goes on until
//! `Cancel`, and dropping [`Reading`] cancels both and joins.

mod download;
mod job;
mod panel;
mod system;
mod texts;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use tt_core::Appearance;
use tt_core::capture::Rect;
use tt_win::ocr::tesseract::InstallError;
use tt_win::ocr::{Cancel, matching};

use crate::output::Workers;
use crate::shot::Shot;
#[cfg(test)]
pub(crate) use job::{Answer, Engine, LanguageChoice, Listing, OfferKind, Outcome, Source};
pub(crate) use panel::{Panel, Screen};
pub(crate) use system::{Desktop, Hands, Readers, System};

/// The notices of the libraries inside the downloaded engine.
const NOTICES: &str = include_str!("ocr/notices.txt");
const NOTICES_FILE: &str = "third-party-notices.txt";

/// What the module wants to hear of.
#[derive(Clone)]
pub(crate) struct Hooks {
    /// A language was chosen in the panel (`""` = Automatic).
    pub remember: Rc<dyn Fn(String)>,
    /// An engine or language pack was installed or removed.
    pub changed: Rc<dyn Fn()>,
}

impl Default for Hooks {
    fn default() -> Self {
        Self {
            remember: Rc::new(|_| {}),
            changed: Rc::new(|| {}),
        }
    }
}

struct Inner {
    readers: RefCell<Arc<dyn Readers>>,
    hands: RefCell<Rc<dyn Hands>>,
    workers: RefCell<Workers>,
    panel: RefCell<Option<Panel>>,
    /// The `ocr_language` setting (`""` = Automatic).
    language: RefCell<String>,
    appearance: RefCell<Appearance>,
    hooks: RefCell<Hooks>,
    /// The folder the downloaded engine lives in.
    root: RefCell<PathBuf>,
    /// Numbers every job, so that a late answer is dropped.
    jobs: Cell<u64>,
    /// A download in flight, with or without a panel on it.
    download: RefCell<Option<download::Download>>,
    /// Why a download failed while no panel showed it.
    failed: RefCell<Option<download::Failure>>,
    /// Target of the last displayed download failure, for `Try again`.
    last_failed_target: RefCell<Option<download::Target>>,
    /// A language picked in the panel, and the job that reads it.
    picked: RefCell<Option<(u64, String)>>,
    /// The language text was last read in.
    last_read: RefCell<String>,
}

pub(crate) struct Reading(Rc<Inner>);

impl Reading {
    pub(crate) fn new(root: PathBuf, appearance: Appearance) -> Self {
        Self(Rc::new(Inner {
            readers: RefCell::new(Arc::new(System::new(root.clone()))),
            hands: RefCell::new(Rc::new(Desktop)),
            workers: RefCell::new(Workers::named("tt-ocr")),
            panel: RefCell::default(),
            language: RefCell::default(),
            appearance: RefCell::new(appearance),
            hooks: RefCell::default(),
            root: RefCell::new(root),
            jobs: Cell::new(0),
            download: RefCell::default(),
            failed: RefCell::default(),
            last_failed_target: RefCell::default(),
            picked: RefCell::default(),
            last_read: RefCell::default(),
        }))
    }

    /// Tests read and copy with stand-ins.
    #[cfg(test)]
    pub(crate) fn replace(&self, readers: Arc<dyn Readers>, hands: Rc<dyn Hands>) {
        *self.0.readers.borrow_mut() = readers;
        *self.0.hands.borrow_mut() = hands;
    }

    pub(crate) fn set_hooks(&self, hooks: Hooks) {
        *self.0.hooks.borrow_mut() = hooks;
    }

    pub(crate) fn set_language(&self, setting: &str) {
        setting.clone_into(&mut self.0.language.borrow_mut());
    }

    pub(crate) fn set_appearance(&self, appearance: Appearance) {
        *self.0.appearance.borrow_mut() = appearance;
        if let Some(panel) = self.0.panel.borrow().as_ref() {
            panel.set_theme(&appearance);
        }
    }

    /// Reads `shot` in a new panel beside `at`, where its picture was on screen.
    pub(crate) fn read(&self, shot: Shot, at: Option<Rect>) {
        let (work, dpi) = (shot.place.work, shot.place.dpi);
        if self.0.open(Some(shot), Screen { work, dpi, at }) {
            self.0.start_reading(None, true);
        }
    }

    /// The offer of the downloaded Vietnamese engine by itself, from the settings page.
    pub(crate) fn offer(&self, screen: Screen) {
        if self.0.open(None, screen) {
            self.0.show_offer_or_ready();
        }
    }

    /// Deletes the engine TinyToys downloaded itself; Windows packages are left to Windows.
    pub(crate) fn remove(&self) -> Result<(), &'static str> {
        self.close();
        let readers = Arc::clone(&self.0.readers.borrow());
        let removed: Result<(), InstallError> = readers.remove();
        // ours, and only there when it was asked for
        let _ = std::fs::remove_file(self.0.root.borrow().join(NOTICES_FILE));
        let changed = Rc::clone(&self.0.hooks.borrow().changed);
        changed();
        removed.map_err(|error| texts::remove_error(&error))
    }

    /// Writes the notices beside the engine and returns the file, to be shown.
    pub(crate) fn notices(&self) -> std::io::Result<PathBuf> {
        let root = self.0.root.borrow().clone();
        std::fs::create_dir_all(&root)?;
        let file = root.join(NOTICES_FILE);
        std::fs::write(&file, NOTICES)?;
        Ok(file)
    }

    pub(crate) fn close(&self) {
        self.0.close();
    }

    /// Off and quit: cancelled first, so that joining the threads is quick.
    pub(crate) fn shutdown(&self) {
        self.0.cancel_download();
        self.0.close();
        drop(self.0.workers.take());
    }

    #[cfg(test)]
    pub(crate) fn window(&self) -> Option<slint::Weak<crate::ui::ReadWindow>> {
        self.0.panel.borrow().as_ref().map(Panel::weak)
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl Inner {
    /// A panel in place of the one there is.
    fn open(self: &Rc<Self>, source: Option<Shot>, screen: Screen) -> bool {
        self.close();
        let weak = Rc::downgrade(self);
        let appearance = *self.appearance.borrow();
        let made = Panel::new(source, screen, &appearance, move |event| {
            if let Some(inner) = weak.upgrade() {
                inner.event(event);
            }
        });
        match made {
            Ok(panel) => {
                *self.panel.borrow_mut() = Some(panel);
                true
            }
            Err(error) => {
                tracing::error!(%error, "the reading panel could not be shown");
                false
            }
        }
    }

    fn close(&self) {
        let panel = self.panel.borrow_mut().take();
        if let Some(panel) = panel {
            panel.cancel.cancel();
        }
    }

    /// A new job for the panel: the one before is cancelled.
    fn next_job(&self) -> Option<(u64, Cancel)> {
        let mut panel = self.panel.borrow_mut();
        let panel = panel.as_mut()?;
        self.jobs.set(self.jobs.get() + 1);
        panel.cancel.cancel();
        panel.cancel = Cancel::new();
        panel.job = self.jobs.get();
        Some((panel.job, panel.cancel.clone()))
    }

    fn start_reading(self: &Rc<Self>, language: Option<String>, codes: bool) {
        let Some((number, cancel)) = self.next_job() else {
            return;
        };
        let request = {
            let panel = self.panel.borrow();
            let Some(panel) = panel.as_ref() else { return };
            let Some(shot) = panel.source.clone() else {
                return;
            };
            panel.show_working();
            job::Request {
                shot,
                flat: panel.flat.clone(),
                setting: self.language.borrow().clone(),
                language,
                codes,
            }
        };
        let readers = Arc::clone(&self.readers.borrow());
        let weak = Rc::downgrade(self);
        self.workers.borrow_mut().run(
            move || job::run(readers.as_ref(), request, &cancel),
            move |answer| {
                if let Some(inner) = weak.upgrade() {
                    inner.answered(number, answer);
                }
            },
        );
    }

    fn answered(&self, number: u64, answer: job::Answer) {
        if self.panel.borrow().as_ref().map(|p| p.job) != Some(number) {
            return;
        }
        let picked = self.picked.borrow_mut().take();
        if matches!(answer.outcome, job::Outcome::Text(_))
            && let Some(choice) = answer.listing.active()
        {
            choice.tag.clone_into(&mut self.last_read.borrow_mut());
        }
        // Save the choice only when something here can actually read it.
        if let Some((job, tag)) = picked
            && job == number
            && answer.listing.active_engine.is_some()
        {
            self.set_and_remember(&tag);
        }
        let offer = match &answer.outcome {
            job::Outcome::Offer(kind) => Some(kind.clone()),
            _ => None,
        };
        if let Some(panel) = self.panel.borrow_mut().as_mut() {
            panel.show(answer);
        }
        if let Some(offer) = offer {
            self.show_download_state(&offer);
        }
    }

    /// The tag of an installed English reader.
    fn english(&self) -> Option<String> {
        let languages = self.readers.borrow().languages();
        matching(&languages, "en").map(|found| found.tag.clone())
    }

    /// `Not now`: reads with the last language that can be read, else closes.
    fn not_now(self: &Rc<Self>) {
        let readable = {
            let panel = self.panel.borrow();
            let panel = panel.as_ref().filter(|panel| panel.source.is_some());
            panel.and_then(|panel| {
                let installed: Vec<&job::LanguageChoice> = panel
                    .listing
                    .languages
                    .iter()
                    .filter(|l| l.installed && !l.tag.is_empty())
                    .collect();
                let (last, saved) = (self.last_read.borrow(), self.language.borrow());
                [last.as_str(), saved.as_str(), "en"]
                    .iter()
                    .filter(|t| !t.is_empty())
                    .find_map(|tag| {
                        installed
                            .iter()
                            .find(|c| tt_win::ocr::catalog::same_tag(&c.tag, tag))
                            .or_else(|| {
                                let p = tag.split('-').next().unwrap_or("");
                                installed.iter().find(|c| {
                                    c.tag
                                        .split('-')
                                        .next()
                                        .is_some_and(|cp| cp.eq_ignore_ascii_case(p))
                                })
                            })
                    })
                    .or_else(|| installed.first())
                    .map(|found| found.tag.clone())
            })
        };
        match readable {
            Some(tag) => self.start_reading(Some(tag), false),
            None => self.close(),
        }
    }

    pub(super) fn open_language_settings(&self) {
        let hands = Rc::clone(&self.hands.borrow());
        if !hands.open_language_settings()
            && let Some(panel) = self.panel.borrow().as_ref()
        {
            panel.set_note(texts::SETTINGS_NOT_OPENED, true);
        }
    }

    fn event(self: &Rc<Self>, event: panel::Event) {
        use panel::Event;
        match event {
            Event::Close => self.close(),
            Event::Language(at) => {
                let tag = self
                    .panel
                    .borrow()
                    .as_ref()
                    .and_then(|p| p.listing.languages.get(at))
                    .map(|l| l.tag.clone());
                if let Some(tag) = tag {
                    self.keep_choice(&tag);
                    self.start_reading(Some(tag.clone()), false);
                    *self.picked.borrow_mut() = Some((self.jobs.get(), tag));
                }
            }
            Event::Search(query) => {
                if let Some(panel) = self.panel.borrow_mut().as_mut() {
                    panel.filter_languages(&query);
                }
            }
            Event::Primary => {
                let is_retry = self
                    .panel
                    .borrow()
                    .as_ref()
                    .is_some_and(|p| p.primary_is_retry());
                let is_settings = self
                    .panel
                    .borrow()
                    .as_ref()
                    .is_some_and(|p| p.primary_is_settings());
                if is_settings {
                    self.open_language_settings();
                } else if is_retry {
                    self.retry_download();
                } else {
                    self.download_offer();
                }
            }
            Event::CancelDownload => self.cancel_download(),
            Event::NotNow => self.not_now(),
            Event::OpenSettings => self.open_language_settings(),
            Event::ReadText => self.start_reading(None, false),
            Event::UseEnglish => {
                if let Some(tag) = self.english() {
                    self.set_and_remember(&tag);
                    self.start_reading(Some(tag), false);
                }
            }
            Event::Copy(text) => {
                let hands = Rc::clone(&self.hands.borrow());
                let copied = hands.copy(&text);
                if let Some(panel) = self.panel.borrow().as_ref() {
                    let note = if copied {
                        texts::COPIED
                    } else {
                        texts::NOT_COPIED
                    };
                    panel.set_note(note, !copied);
                }
            }
            Event::Open(url) => {
                let hands = Rc::clone(&self.hands.borrow());
                if !hands.open_link(&url)
                    && let Some(panel) = self.panel.borrow().as_ref()
                {
                    panel.set_note(texts::NOT_OPENED, true);
                }
            }
        }
    }

    fn set_and_remember(&self, tag: &str) {
        tag.clone_into(&mut self.language.borrow_mut());
        let remember = Rc::clone(&self.hooks.borrow().remember);
        remember(tag.to_owned());
    }
}

#[cfg(test)]
mod tests;
