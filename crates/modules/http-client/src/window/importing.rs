//! The Import dialog and the report. Files are read on a worker thread and made on the disk
//! thread; the dialog can be cancelled at every step, and nothing is made before the source was
//! read and parsed.

use std::path::{Path, PathBuf};

use slint::ComponentHandle;
use tt_http::curl::parse::looks_like_curl;
use tt_win::file_dialog::{Filter, Request};

use super::Inner;
use super::asking::Pick;
use super::state::Dialog;
use crate::collections::Target;
use crate::request::curl::import;
use crate::request::prepare::Scope;
use crate::transfer::source::{self, Detected, Kind};
use crate::ui::HttpData;

mod form;
mod running;

pub(crate) use form::{Cancel, ImportForm, Phase, ReportForm};

/// A command above this is not parsed while it is typed.
const PREVIEWED: usize = 256 * 1024;
const NOT_CURL: &str = "This is not a cURL command.";
const CANCELLED: &str = "Import cancelled. Nothing was created.";

impl Inner {
    /// Where new collections are made.
    pub(super) fn collections_parent(&self) -> Option<PathBuf> {
        let chosen = self.stored.borrow().collections_folder.clone();
        if chosen.is_empty() {
            self.services
                .desktop
                .documents()
                .map(|documents| documents.join("TinyToys HTTP"))
        } else {
            Some(PathBuf::from(chosen))
        }
    }

    pub(crate) fn open_import(&self) -> bool {
        let number = self.number();
        let parent = self.collections_parent();
        {
            let mut state = self.state.borrow_mut();
            // secrets can't be stored before the local files were read
            if !state.loaded || !matches!(state.dialog, Dialog::None) {
                return true;
            }
            let open = state
                .books
                .list
                .iter()
                .map(|book| (book.root().to_owned(), book.name().to_owned()))
                .collect();
            state.menu = None;
            state.variable = None;
            state.env_open = false;
            state.dialog = Dialog::Import(Box::new(ImportForm {
                number,
                parent,
                open,
                ..ImportForm::default()
            }));
        }
        true
    }

    /// `Ctrl+I`: the card of the variable the URL's caret is in, else Import.
    pub(crate) fn ctrl_i(&self) -> bool {
        let in_variable = self.ui.get_url_focused() && {
            let url = self.url_of_tab();
            let caret = self.state.borrow().caret;
            crate::environments::name_at(&url, Some(caret)).is_some()
        };
        if in_variable {
            self.ui.global::<HttpData<'_>>().set_var_focus(true);
            self.act_on_variables("variable-card", 0)
        } else {
            self.open_import()
        }
    }

    pub(super) fn import_form<T>(&self, work: impl FnOnce(&mut ImportForm) -> T) -> Option<T> {
        match &mut self.state.borrow_mut().dialog {
            Dialog::Import(form) => Some(work(form)),
            _ => None,
        }
    }

    pub(crate) fn act_on_import(&self, name: &str, at: usize) -> bool {
        match name {
            "import" => return self.open_import(),
            "ctrl-i" => return self.ctrl_i(),
            "imp-kind" => {
                self.import_form(|form| {
                    if form.phase == Phase::Idle {
                        form.kind = Kind::at(at);
                        form.error.clear();
                    }
                });
            }
            "imp-into" => {
                self.import_form(|form| {
                    if form.phase == Phase::Idle {
                        form.into = at.min(form.open.len());
                    }
                });
            }
            "imp-source" => self.choose_source(),
            "imp-save-in" => {
                let token = self.number();
                if self.import_form(|form| form.phase == Phase::Idle) == Some(true) {
                    self.state.borrow_mut().picking = Some((token, Pick::SaveIn));
                    self.services.desktop.choose_folder(token, self.ui.window());
                }
            }
            "imp-run" => self.run_import(),
            "imp-cancel" => self.cancel_import(),
            "rep-copy" => {
                let text = match &self.state.borrow().dialog {
                    Dialog::Report(form) => Some(form.shown.to_text()),
                    _ => None,
                };
                if let Some(text) = text {
                    self.services.desktop.copy(text, false);
                }
            }
            "rep-save" => self.save_report(),
            "rep-open" => {
                let root = match &self.state.borrow().dialog {
                    Dialog::Report(form) => Some(form.root.clone()),
                    _ => None,
                };
                if let Some(root) = root {
                    self.close_dialog();
                    let open = self.state.borrow().books.get(&root).is_some();
                    if open {
                        let mut state = self.state.borrow_mut();
                        if let Some(book) = state.books.get_mut(&root) {
                            book.expanded
                                .insert(tt_http::store::RelPath::root().to_string());
                        }
                        state.books.selected = Some(Target::Collection(root));
                    } else {
                        self.open_collection(root);
                    }
                }
            }
            _ => return false,
        }
        true
    }

    fn choose_source(&self) {
        let token = self.number();
        let Some((kind, idle)) = self.import_form(|form| (form.kind, form.phase == Phase::Idle))
        else {
            return;
        };
        if !idle || kind == Kind::Curl {
            return;
        }
        self.state.borrow_mut().picking = Some((token, Pick::Source));
        if kind.is_folder() {
            self.services.desktop.choose_folder(token, self.ui.window());
        } else {
            let request = Request {
                filters: kind.filters(),
                ..Request::default()
            };
            self.services
                .desktop
                .choose_file(token, request, self.ui.window());
        }
    }

    pub(super) fn save_in_chosen(&self, path: PathBuf) {
        self.import_form(|form| form.parent = Some(path));
    }

    /// The picker answered; what the file is, is looked at off the UI thread.
    pub(super) fn source_chosen(&self, path: PathBuf) {
        let Some(Some(number)) = self.import_form(|form| {
            form.error.clear();
            if form.kind.is_folder() {
                form.folder = Some(path.clone());
                None
            } else {
                form.file = Some(path.clone());
                form.environments_only = false;
                Some(form.number)
            }
        }) else {
            return;
        };
        let job = self.job(
            move || (source::detect(&path), path),
            move |window, (detected, path)| window.detected(number, &path, detected),
        );
        self.services.desktop.run(job);
    }

    fn detected(&self, number: u64, path: &Path, detected: Detected) {
        self.import_form(|form| {
            let current = form.number == number
                && form.phase == Phase::Idle
                && form.file.as_deref() == Some(path);
            if current {
                if let Some(kind) = detected.kind {
                    form.kind = kind;
                }
                form.environments_only = detected.environments_only;
            }
        });
        self.sync();
    }

    pub(super) fn command_typed(&self, text: &str) {
        let note = if text.len() <= PREVIEWED && looks_like_curl(text) {
            import(text, &Scope::default()).map(|i| i.note)
        } else {
            Ok(String::new())
        };
        self.import_form(|form| {
            text.clone_into(&mut form.command);
            form.command_note = note.unwrap_or_default();
            form.error.clear();
        });
    }

    fn run_command(&self) {
        let Some(command) = self.import_form(|form| form.command.clone()) else {
            return;
        };
        let problem = if looks_like_curl(&command) {
            import(&command, &Scope::default()).err()
        } else {
            Some(NOT_CURL.to_owned())
        };
        if let Some(problem) = problem {
            self.import_form(|form| form.error = problem);
            return;
        }
        self.close_dialog();
        self.import_command(&command);
    }

    /// While files are being written the dialog stays until they are taken away again.
    fn cancel_import(&self) {
        let writing = self.import_form(|form| {
            let writing = matches!(form.phase, Phase::Writing | Phase::Cancelling);
            if writing {
                form.cancel.set();
                form.phase = Phase::Cancelling;
            }
            writing
        });
        if writing == Some(false) {
            self.close_dialog();
        }
    }

    fn save_report(&self) {
        let text = match &self.state.borrow().dialog {
            Dialog::Report(form) => form.shown.to_text(),
            _ => return,
        };
        let token = self.number();
        self.state.borrow_mut().report_saving = Some((token, text));
        let request = Request {
            filters: vec![Filter {
                name: "Text".to_owned(),
                pattern: "*.txt".to_owned(),
            }],
            file_name: "import-report.txt".to_owned(),
            default_extension: "txt".to_owned(),
        };
        self.services
            .desktop
            .save_file(token, request, self.ui.window());
    }
}
