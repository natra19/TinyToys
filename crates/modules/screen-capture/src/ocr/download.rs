//! Downloading a missing language: Tesseract (Vietnamese) or a Windows OCR optional feature.
//! The download belongs to the tool, not the panel: closing the panel leaves it running, and
//! reopening it shows its progress or failure.

use std::rc::Rc;
use std::sync::Arc;

use tt_win::ocr::Cancel;
use tt_win::ocr::fod::FodError;
use tt_win::ocr::tesseract::InstallError;

use super::{Inner, job, texts};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Tesseract,
    Windows { tag: String, name: String },
}

impl Target {
    pub(super) fn tag(&self) -> &str {
        match self {
            Self::Tesseract => job::VIETNAMESE,
            Self::Windows { tag, .. } => tag.as_str(),
        }
    }

    pub(super) fn name(&self) -> &str {
        match self {
            Self::Tesseract => job::VIETNAMESE_NATIVE,
            Self::Windows { name, .. } => name.as_str(),
        }
    }

    pub(super) fn matches_offer(&self, offer: &job::OfferKind) -> bool {
        match (self, offer) {
            (Self::Tesseract, job::OfferKind::Tesseract { .. }) => true,
            (Self::Windows { tag, .. }, job::OfferKind::Windows { tag: other, .. }) => {
                tt_win::ocr::catalog::same_tag(tag, other)
            }
            _ => false,
        }
    }
}

pub(super) struct Download {
    pub(super) target: Target,
    cancel: Cancel,
    received: u64,
    total: u64,
    /// Asked for from a capture: becomes the chosen language when finished.
    remember: bool,
}

#[derive(Clone, Debug)]
pub(super) struct Failure {
    pub(super) target: Target,
    pub(super) text: String,
    pub(super) suggest_settings: bool,
}

impl Inner {
    /// Only for the user's explicit click on the offer's Download button.
    pub(super) fn download_offer(self: &Rc<Self>) {
        let offer = self.panel.borrow().as_ref().and_then(|p| p.offer.clone());
        let Some(offer) = offer else {
            return;
        };
        match offer {
            job::OfferKind::Tesseract { .. } => self.start_or_show_download(Target::Tesseract),
            job::OfferKind::Windows { packaged: true, .. } => self.open_language_settings(),
            job::OfferKind::Windows { tag, name, .. } => {
                self.start_or_show_download(Target::Windows { tag, name });
            }
        }
    }

    /// Retry after a download failure.
    pub(super) fn retry_download(self: &Rc<Self>) {
        let target = self.last_failed_target.borrow().clone().or_else(|| {
            self.panel.borrow().as_ref().and_then(|p| {
                p.offer.as_ref().map(|o| match o {
                    job::OfferKind::Tesseract { .. } => Target::Tesseract,
                    job::OfferKind::Windows { tag, name, .. } => Target::Windows {
                        tag: tag.clone(),
                        name: name.clone(),
                    },
                })
            })
        });
        if let Some(target) = target {
            self.start_or_show_download(target);
        }
    }

    fn start_or_show_download(self: &Rc<Self>, target: Target) {
        if self.download.borrow().is_none() {
            self.begin_download(target);
        }
        self.show_running();
    }

    fn begin_download(self: &Rc<Self>, target: Target) {
        self.failed.borrow_mut().take();
        *self.last_failed_target.borrow_mut() = None;
        let cancel = Cancel::new();
        let readers = Arc::clone(&self.readers.borrow());
        let reads = self
            .panel
            .borrow()
            .as_ref()
            .is_some_and(|p| p.source.is_some());
        let total = match target {
            Target::Tesseract => readers.download_size(),
            Target::Windows { .. } => 0,
        };
        *self.download.borrow_mut() = Some(Download {
            target: target.clone(),
            cancel: cancel.clone(),
            received: 0,
            total,
            remember: reads,
        });
        match target {
            Target::Tesseract => {
                let weak = Rc::downgrade(self);
                let progress =
                    self.workers
                        .borrow_mut()
                        .stream(move |(received, total): (u64, u64)| {
                            if let Some(inner) = weak.upgrade() {
                                inner.progressed(received, total);
                            }
                        });
                let weak = Rc::downgrade(self);
                self.workers.borrow_mut().run(
                    move || {
                        let mut shown = u64::MAX;
                        readers.install(&cancel, &mut |received, total| {
                            if received / 100_000 != shown || received >= total {
                                shown = received / 100_000;
                                progress((received, total));
                            }
                        })
                    },
                    move |result| {
                        if let Some(inner) = weak.upgrade() {
                            inner.tesseract_installed(result);
                        }
                    },
                );
            }
            Target::Windows { tag, .. } => {
                let weak = Rc::downgrade(self);
                self.workers.borrow_mut().run(
                    move || readers.install_windows_language(&tag, &cancel),
                    move |result| {
                        if let Some(inner) = weak.upgrade() {
                            inner.windows_installed(result);
                        }
                    },
                );
            }
        }
    }

    fn progressed(&self, received: u64, total: u64) {
        if let Some(download) = self.download.borrow_mut().as_mut() {
            download.received = received;
            download.total = total;
        }
        if let Some(panel) = self.panel.borrow().as_ref()
            && panel.downloading()
        {
            panel.show_progress(received, total);
        }
    }

    pub(super) fn cancel_download(&self) {
        if let Some(download) = self.download.borrow().as_ref() {
            download.cancel.cancel();
        }
    }

    /// Another language was picked while a download runs: that choice stays.
    pub(super) fn keep_choice(&self, tag: &str) {
        if let Some(download) = self.download.borrow_mut().as_mut()
            && !tt_win::ocr::catalog::same_tag(download.target.tag(), tag)
        {
            download.remember = false;
        }
    }

    /// The progress of a running download in the panel.
    fn show_running(&self) -> bool {
        let Some((target, received, total)) = self
            .download
            .borrow()
            .as_ref()
            .map(|d| (d.target.clone(), d.received, d.total))
        else {
            return false;
        };
        self.next_job();
        if let Some(panel) = self.panel.borrow_mut().as_mut() {
            match target {
                Target::Tesseract => {
                    panel.show_downloading_tesseract(total);
                    panel.show_progress(received, total);
                }
                Target::Windows { tag, name } => {
                    panel.show_downloading_windows(&tag, &name);
                }
            }
        }
        true
    }

    /// When an offer is displayed: resume progress or show a missed failure if it matches.
    pub(super) fn show_download_state(&self, offer: &job::OfferKind) {
        if let Some(running) = self.download.borrow().as_ref()
            && running.target.matches_offer(offer)
        {
            self.show_running();
            return;
        }
        let matching_failure = self
            .failed
            .borrow()
            .as_ref()
            .is_some_and(|f| f.target.matches_offer(offer));
        if matching_failure && let Some(failure) = self.failed.borrow_mut().take() {
            self.show_failure(failure);
        }
    }

    /// The settings page asked for the Vietnamese Tesseract download: nothing to read.
    pub(super) fn show_offer_or_ready(&self) {
        if self.show_running() {
            return;
        }
        let readers = Arc::clone(&self.readers.borrow());
        let offer = job::OfferKind::Tesseract {
            size: readers.download_size(),
        };
        if let Some(panel) = self.panel.borrow_mut().as_mut() {
            if readers.installed() {
                panel.show_message(texts::READY, false);
            } else {
                panel.show_offer(offer.clone());
            }
        }
        if !readers.installed() {
            self.show_download_state(&offer);
        }
    }

    fn show_failure(&self, failure: Failure) {
        let reads = self
            .panel
            .borrow()
            .as_ref()
            .is_some_and(|p| p.source.is_some());
        let english = reads && self.english().is_some();
        *self.last_failed_target.borrow_mut() = Some(failure.target);
        if let Some(panel) = self.panel.borrow_mut().as_mut() {
            panel.show_download_failed(&failure.text, english, failure.suggest_settings);
        }
    }

    fn tesseract_installed(self: &Rc<Self>, result: Result<(), InstallError>) {
        let Some(done) = self.download.borrow_mut().take() else {
            return;
        };
        let failure = result.err().map(|e| (texts::install_error(&e), false));
        self.finish_install(done, failure);
    }

    fn windows_installed(self: &Rc<Self>, result: Result<(), FodError>) {
        let Some(done) = self.download.borrow_mut().take() else {
            return;
        };
        let failure = result
            .err()
            .map(|e| (texts::fod_error(e), texts::fod_suggests_settings(e)));
        self.finish_install(done, failure);
    }

    fn finish_install(self: &Rc<Self>, done: Download, failure: Option<(Option<String>, bool)>) {
        let tag = done.target.tag().to_owned();
        let name = done.target.name().to_owned();
        if failure.is_none() {
            let changed = Rc::clone(&self.hooks.borrow().changed);
            changed();
            if done.remember {
                self.set_and_remember(&tag);
            }
        }
        let waiting = self
            .panel
            .borrow()
            .as_ref()
            .filter(|p| p.downloading())
            .map(|p| p.source.is_some());
        match failure {
            None => match waiting {
                Some(true) => self.start_reading(Some(tag), false),
                Some(false) => {
                    if let Some(panel) = self.panel.borrow_mut().as_mut() {
                        let ready = match done.target {
                            Target::Tesseract => texts::READY.to_owned(),
                            Target::Windows { .. } => texts::windows_ready(&name),
                        };
                        panel.show_message(&ready, false);
                    }
                }
                None => {}
            },
            Some((Some(text), suggest_settings)) => {
                let fail = Failure {
                    target: done.target,
                    text,
                    suggest_settings,
                };
                if waiting.is_some() {
                    self.show_failure(fail);
                } else {
                    *self.failed.borrow_mut() = Some(fail);
                }
            }
            Some((None, _)) => {
                if waiting.is_some() {
                    let offer = self.panel.borrow().as_ref().and_then(|p| p.offer.clone());
                    if let Some(offer) = offer {
                        if let Some(panel) = self.panel.borrow_mut().as_mut() {
                            panel.show_offer(offer);
                        }
                    } else {
                        self.show_offer_or_ready();
                    }
                }
            }
        }
    }
}
