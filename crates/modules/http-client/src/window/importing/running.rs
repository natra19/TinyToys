//! Reading the source and writing what it holds, off the UI thread.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tt_http::import::Bundle;
use tt_http::store::CollectionDir;
use tt_http::store::trust::CollectionKey;

use super::{CANCELLED, Cancel, ImportForm, Phase, ReportForm};
use crate::adapters;
use crate::transfer::Stop;
use crate::transfer::report::{self, Shown};
use crate::transfer::source::{self, Kind};
use crate::transfer::write::{self, Vault, Written};
use crate::window::Inner;
use crate::window::state::Dialog;

impl Inner {
    pub(super) fn run_import(&self) {
        let Some(Some((kind, number, path, cancel))) = self.import_form(|form| {
            if !form.ready() {
                return None;
            }
            if form.kind == Kind::Curl {
                return Some((Kind::Curl, form.number, PathBuf::new(), Arc::default()));
            }
            let path = form.source()?.to_owned();
            form.phase = Phase::Reading;
            form.error.clear();
            form.cancel = Cancel::default();
            Some((form.kind, form.number, path, form.cancel.flag()))
        }) else {
            return;
        };
        if kind == Kind::Curl {
            return self.run_command();
        }
        let seed = adapters::random();
        let job = self.job(
            move || source::read(kind, &path, seed, &cancel),
            move |window, read| window.source_read(number, read),
        );
        self.services.desktop.run(job);
    }

    /// The source is parsed: now it is made.
    fn source_read(&self, number: u64, read: Result<Bundle, Stop>) {
        let current = |form: &mut ImportForm| {
            (form.number == number && form.phase == Phase::Reading).then(|| {
                (
                    form.existing().map(Path::to_owned),
                    form.parent.clone(),
                    form.cancel.flag(),
                )
            })
        };
        let Some(Some((existing, parent, cancel))) = self.import_form(current) else {
            return;
        };
        let bundle = match read {
            Ok(bundle) => bundle,
            Err(stop) => return self.import_stopped(number, stop),
        };
        // environments were expected, but the file holds requests
        let existing = existing.filter(|_| bundle.items.is_empty());
        let into = existing.and_then(|root| {
            let state = self.state.borrow();
            let book = state.books.get(&root)?;
            Some((book.dir.clone(), book.key(), book.name().to_owned()))
        });
        if into.is_none() && parent.is_none() {
            let stop = Stop::because("choose a folder to save in");
            return self.import_stopped(number, stop);
        }
        self.import_form(|form| form.phase = Phase::Writing);
        let added = into.is_some();
        let vault = Vault {
            store: self.store.clone(),
            shared: self.local.clone(),
        };
        let job = self.job(
            move || made(&bundle, into, parent, &vault, &cancel),
            move |window, made| window.imported(number, added, made),
        );
        self.services.desktop.disk(job);
        self.sync();
    }

    fn imported(&self, number: u64, added: bool, made: Result<(Shown, PathBuf), Stop>) {
        if added && made.is_ok() {
            self.reload();
        }
        let current = self.import_form(|form| form.number == number) == Some(true);
        match made {
            Ok((shown, root)) if current => {
                self.state.borrow_mut().dialog =
                    Dialog::Report(Box::new(ReportForm { shown, root }));
            }
            // the dialog is gone: say at least where it went
            Ok((shown, _)) => self.toast(&shown.summary),
            Err(stop) => self.import_stopped(number, stop),
        }
        self.sync();
    }

    pub(super) fn import_stopped(&self, number: u64, stop: Stop) {
        if self.import_form(|form| form.number == number) != Some(true) {
            return;
        }
        match stop {
            Stop::Cancelled => {
                self.close_dialog();
                self.toast(CANCELLED);
            }
            Stop::Failed(reason) => {
                self.import_form(|form| {
                    form.phase = Phase::Idle;
                    form.error = reason;
                });
            }
        }
        self.sync();
    }
}

/// On the disk thread: makes the files and says what was made.
fn made(
    bundle: &Bundle,
    into: Option<(CollectionDir, Option<CollectionKey>, String)>,
    parent: Option<PathBuf>,
    vault: &Vault,
    cancel: &AtomicBool,
) -> Result<(Shown, PathBuf), Stop> {
    let mut step = || {
        if cancel.load(Ordering::SeqCst) {
            Err(Stop::Cancelled)
        } else {
            Ok(())
        }
    };
    let written: Result<Written, Stop> =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match (into, parent) {
            (Some((dir, key, name)), _) => {
                write::into_collection(&dir, key.as_ref(), &name, bundle, vault, &mut step)
            }
            (None, Some(parent)) => write::new_collection(
                &parent,
                bundle,
                adapters::random(),
                tt_win::atomic_file::move_new,
                vault,
                &mut step,
            ),
            (None, None) => Err(Stop::because("choose a folder to save in")),
        }))
        .unwrap_or_else(|_| Err(Stop::because("a file couldn't be written")));
    written.map(|written| (report::shown(bundle, &written), written.root))
}
