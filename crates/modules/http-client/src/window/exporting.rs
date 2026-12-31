//! The Export dialog. What would be left out is worked out before anything is written, again
//! whenever the format or the secrets option changes.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use slint::ComponentHandle;
use tt_http::export::Export;
use tt_win::file_dialog::{Filter, Request};

use super::Inner;
use super::desktop::SaveTo;
use super::state::Dialog;
use crate::transfer::export::{self, Done, Failed, Format};

/// The place the save dialog gave; written through it, so that its question holds.
pub(crate) type Chosen = Arc<Mutex<Box<dyn SaveTo>>>;

/// Set when the next preview starts, and when the dialog is gone.
#[derive(Default)]
pub(crate) struct CancelOnDrop(pub(crate) Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(crate) struct ExportForm {
    pub(crate) number: u64,
    pub(crate) root: PathBuf,
    pub(crate) name: String,
    pub(crate) format: Format,
    /// Off every time the dialog opens.
    pub(crate) secrets: bool,
    pub(crate) target: Option<(PathBuf, Chosen)>,
    /// The save dialog that is up.
    pub(crate) picking: Option<u64>,
    /// `None` while it is worked out; what is written is exactly what was listed.
    pub(crate) preview: Option<Arc<Export>>,
    /// The preview asked for last.
    pub(crate) wanted: u64,
    /// Stops the preview that is being worked out.
    pub(crate) working: CancelOnDrop,
    /// Files beside the chosen one that the user is asked about.
    pub(crate) replace: Vec<String>,
    pub(crate) writing: bool,
    /// Open tabs of this collection have changes that are not in its files.
    pub(crate) unsaved: bool,
    pub(crate) error: String,
}

impl ExportForm {
    pub(crate) fn ready(&self) -> bool {
        !self.writing && self.target.is_some() && self.preview.is_some()
    }
}

impl Inner {
    fn export_form<T>(&self, work: impl FnOnce(&mut ExportForm) -> T) -> Option<T> {
        match &mut self.state.borrow_mut().dialog {
            Dialog::Export(form) => Some(work(form)),
            _ => None,
        }
    }

    pub(crate) fn open_export(&self, root: &Path) {
        let number = self.number();
        {
            let mut state = self.state.borrow_mut();
            if !state.loaded || !matches!(state.dialog, Dialog::None) {
                return;
            }
            let Some(name) = state.books.get(root).map(|book| book.name().to_owned()) else {
                return;
            };
            let unsaved = state
                .tabs
                .iter()
                .any(|tab| tab.draft.unsaved && tab.draft.collection.as_deref() == Some(root));
            state.dialog = Dialog::Export(Box::new(ExportForm {
                number,
                root: root.to_owned(),
                name,
                unsaved,
                ..ExportForm::default()
            }));
        }
        self.preview_export();
    }

    fn preview_export(&self) {
        let wanted = self.number();
        let cancel = CancelOnDrop::default();
        let cancelled = cancel.0.clone();
        let Some((root, format, secrets)) = self.export_form(|form| {
            form.working = cancel;
            form.preview = None;
            form.replace.clear();
            form.error.clear();
            form.wanted = wanted;
            (form.root.clone(), form.format, form.secrets)
        }) else {
            return;
        };
        let Some(dir) = self
            .state
            .borrow()
            .books
            .get(&root)
            .map(|book| book.dir.clone())
        else {
            return;
        };
        let shared = self.local.clone();
        let job = self.job(
            move || {
                let (values, state) = {
                    let kept = shared.lock();
                    (kept.secrets.clone(), kept.state.clone())
                };
                let cancelled = || cancelled.load(Ordering::Relaxed);
                export::preview(&dir, &values, &state, format, secrets, &cancelled)
            },
            move |window, preview| {
                window.export_form(|form| {
                    if form.wanted == wanted {
                        match preview {
                            Ok(export) => form.preview = Some(Arc::new(export)),
                            Err(reason) => form.error = reason,
                        }
                    }
                });
                window.sync();
            },
        );
        // a large collection takes long: responses must not wait for it
        self.services.desktop.aside(job);
    }

    pub(crate) fn act_on_export(&self, name: &str, at: usize) -> bool {
        match name {
            "exp-format" => {
                let changed = self.export_form(|form| {
                    let format = if at == 1 {
                        Format::Http
                    } else {
                        Format::Postman
                    };
                    let changed = !form.writing && form.format != format;
                    if changed {
                        form.format = format;
                        // the chosen name no longer fits
                        form.target = None;
                    }
                    changed
                });
                if changed == Some(true) {
                    self.preview_export();
                }
            }
            "exp-secrets" => {
                let changed = self.export_form(|form| {
                    form.secrets ^= !form.writing;
                    !form.writing
                });
                if changed == Some(true) {
                    self.preview_export();
                }
            }
            "exp-target" => self.choose_target(),
            "exp-run" => self.run_export(),
            "exp-cancel" => {
                // a question about replacing is answered first
                let asked = self.export_form(|form| !std::mem::take(&mut form.replace).is_empty());
                if asked == Some(false) {
                    self.close_dialog();
                }
            }
            _ => return false,
        }
        true
    }

    fn choose_target(&self) {
        let token = self.number();
        let Some(request) = self.export_form(|form| {
            form.picking = Some(token);
            let (name, pattern, extension) = match form.format {
                Format::Postman => ("Postman collection", "*.json", "json"),
                Format::Http => (".http file", "*.http", "http"),
            };
            Request {
                filters: vec![Filter {
                    name: name.to_owned(),
                    pattern: pattern.to_owned(),
                }],
                file_name: form.format.file_name(&form.name),
                default_extension: extension.to_owned(),
            }
        }) else {
            return;
        };
        self.services
            .desktop
            .save_file(token, request, self.ui.window());
    }

    /// The save dialog closed. Gives the answer back if it was not this dialog's.
    pub(super) fn target_chosen(
        &self,
        token: u64,
        target: Option<Box<dyn SaveTo>>,
    ) -> Result<(), Option<Box<dyn SaveTo>>> {
        match &mut self.state.borrow_mut().dialog {
            Dialog::Export(form) if form.picking == Some(token) => {
                form.picking = None;
                if let Some(target) = target {
                    let path = target.path().to_owned();
                    form.target = Some((path, Arc::new(Mutex::new(target))));
                    form.replace.clear();
                    form.error.clear();
                }
                Ok(())
            }
            _ => Err(target),
        }
    }

    fn run_export(&self) {
        let Some(Some((number, target, preview, replace))) = self.export_form(|form| {
            if !form.ready() {
                return None;
            }
            let (_, target) = form.target.as_ref()?;
            let ready = (
                form.number,
                target.clone(),
                form.preview.clone()?,
                form.replace.clone(),
            );
            form.writing = true;
            form.error.clear();
            Some(ready)
        }) else {
            return;
        };
        let job = self.job(
            move || {
                let target = target.lock().unwrap_or_else(PoisonError::into_inner);
                export::write(target.as_ref(), &preview.files, &replace)
            },
            move |window, done| window.exported(number, done),
        );
        self.services.desktop.disk(job);
    }

    fn exported(&self, number: u64, done: Result<Done, Failed>) {
        let current = self.export_form(|form| {
            let current = form.number == number;
            if current {
                form.writing = false;
                match &done {
                    Ok(Done::Ask(names)) => form.replace.clone_from(names),
                    Ok(Done::Written(_)) => {}
                    Err(failed) => {
                        form.replace.clear();
                        form.error.clone_from(&failed.message);
                        // the dialog's answer about the file no longer holds: ask again
                        if failed.changed {
                            form.target = None;
                        }
                    }
                }
            }
            current
        }) == Some(true);
        match done {
            Ok(Done::Written(count)) => {
                if current {
                    self.close_dialog();
                }
                self.toast(&match count {
                    1 => "Exported".to_owned(),
                    n => format!("Exported {n} files"),
                });
            }
            Err(failed) if !current => self.services.context.show_notice(failed.message),
            _ => {}
        }
        self.sync();
    }
}
