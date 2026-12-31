//! The Import dialog through the window: from the picker to the tree, the report, cancel at
//! each step, and nothing sent.

use std::fs;
use std::path::{Path, PathBuf};

use i_slint_backend_testing::ElementHandle;
use slint::{ComponentHandle, Model};
use tt_core::Module;

use super::desktop::Reply;
use crate::module::tests::Setup;
use crate::transfer::tests::{At, MARKER, POSTMAN, everything, file, holds};
use crate::ui::TransferData;

pub(super) struct Importing {
    pub(super) setup: Setup,
    pub(super) folder: tempfile::TempDir,
}

impl Importing {
    pub(super) fn new() -> Self {
        let importing = Self {
            setup: Setup::opened(),
            folder: tempfile::tempdir().expect("folder"),
        };
        *importing.setup.desktop.documents.borrow_mut() = Some(importing.folder.path().into());
        importing.setup.act("import", 0);
        importing
    }

    pub(super) fn transfer<T>(&self, read: impl FnOnce(&TransferData<'_>) -> T) -> T {
        read(&self.setup.ui().global::<TransferData<'_>>())
    }

    pub(super) fn dialog(&self) -> i32 {
        self.setup.data(|d| d.get_dialog())
    }

    /// Acts without letting any job run.
    fn press(&self, name: &str) {
        self.setup.data(|d| d.invoke_act(name.into(), 0));
    }

    /// Runs the job that waits and hands over its answer.
    fn one_job(&self) {
        let job = self.setup.desktop.jobs.borrow_mut().pop_front();
        job.expect("a job")();
        self.setup.deliver();
    }

    pub(super) fn answer_picker(&self, path: &Path) {
        let token = *self.setup.desktop.picks.borrow().last().expect("a picker");
        self.setup.reply(Reply::Picked {
            token,
            path: Some(path.to_owned()),
        });
    }

    /// `Choose` on the segment `kind`, and the file.
    pub(super) fn choose(&self, kind: i32, path: &Path) {
        self.setup.act("imp-kind", kind);
        self.setup.act("imp-source", 0);
        self.answer_picker(path);
    }

    pub(super) fn out(&self) -> PathBuf {
        self.folder.path().join("TinyToys HTTP")
    }

    pub(super) fn file(&self, name: &str, text: &str) -> PathBuf {
        file(self.folder.path(), name, text)
    }

    fn tree(&self) -> Vec<String> {
        self.setup
            .data(|d| d.get_tree().iter().map(|row| row.name.into()).collect())
    }

    fn click(&self, id: &str) {
        self.setup.turn();
        let element: ElementHandle = self.setup.find(id).unwrap_or_else(|| panic!("no {id}"));
        element.invoke_accessible_default_action();
        self.setup.settle();
    }
}

fn nothing_sent(setup: &Setup) {
    assert!(setup.desktop.requests.borrow().is_empty());
    assert!(setup.desktop.script.asked.lock().expect("asked").is_empty());
}

#[test]
fn a_postman_file_from_the_picker_to_the_tree() {
    let importing = Importing::new();
    assert_eq!(importing.dialog(), 7);
    let path = importing.file("shop.postman_collection.json", POSTMAN);
    // chosen on the cURL segment's neighbour: the kind follows the file
    importing.choose(5, &path);
    assert_eq!(importing.transfer(|t| t.get_kind()), 1);
    assert!(importing.transfer(|t| t.get_ready()));
    assert!(importing.transfer(|t| t.get_into_choices().row_count() == 0));
    importing.click("http-import-run");

    assert_eq!(importing.dialog(), 8);
    let title = importing.transfer(|t| t.get_report_title());
    assert!(title.starts_with("Imported with "), "{title}");
    let summary = importing.transfer(|t| t.get_report_summary());
    assert_eq!(summary, "3 requests and 1 folder are now in Book shop.");
    let notes = importing.transfer(|t| t.get_report_notes());
    assert!(
        notes.contains("api_token") && notes.contains("password"),
        "{notes}"
    );
    assert!(!notes.contains(MARKER));
    assert!(importing.transfer(|t| t.get_report_rows().row_count() > 0));
    assert_eq!(
        importing.transfer(|t| t.get_scripts()),
        "TinyToys never runs scripts."
    );
    assert!(!holds(&everything(&importing.out()), MARKER));
    assert!(
        importing.tree().is_empty(),
        "not opened before it is asked for"
    );

    importing.click("http-report-copy");
    let copied = importing.setup.desktop.copies.borrow()[0].0.clone();
    assert!(copied.contains("Where\tNot brought over") && !copied.contains(MARKER));
    importing.click("http-report-save");
    let (token, request) = importing.setup.desktop.saves.borrow()[0].clone();
    assert_eq!(request.file_name, "import-report.txt");
    let saved = importing.folder.path().join("report.txt");
    importing.setup.reply(Reply::Target {
        token,
        target: Some(Box::new(At(saved.clone()))),
    });
    assert_eq!(fs::read_to_string(saved).expect("saved"), copied);

    importing.click("http-report-open");
    assert_eq!(importing.dialog(), 0);
    assert_eq!(importing.tree()[0], "Book shop");
    nothing_sent(&importing.setup);
}

#[test]
fn texts_of_a_file_cannot_disturb_the_report() {
    let importing = Importing::new();
    let hostile = POSTMAN.replace("\"Add\"", "\"A\\u202Edd\\u0007\\nline\"");
    importing.choose(1, &importing.file("shop.json", &hostile));
    importing.setup.act("imp-run", 0);
    let shown: String = importing.transfer(|t| {
        t.get_report_rows()
            .iter()
            .map(|row| format!("{}|{}|", row.at, row.what))
            .collect()
    });
    assert!(shown.contains("line"), "{shown}");
    assert!(
        shown.chars().all(|c| !c.is_control() && c != '\u{202E}'),
        "{shown:?}"
    );
}

#[test]
fn a_file_that_cannot_be_imported_says_why_and_makes_nothing() {
    let importing = Importing::new();
    importing.choose(4, &importing.file("old.yaml", "swagger: '2.0'\n"));
    importing.setup.act("imp-run", 0);
    assert_eq!(importing.dialog(), 7);
    let error = importing.transfer(|t| t.get_error());
    assert!(error.contains("Swagger 2.0"), "{error}");
    assert!(!importing.out().exists());
    assert!(importing.transfer(|t| t.get_ready()), "another try");
    nothing_sent(&importing.setup);
}

#[test]
fn a_cancel_while_reading_closes_and_makes_nothing() {
    let importing = Importing::new();
    importing.choose(1, &importing.file("shop.json", POSTMAN));
    importing.press("imp-run");
    assert_eq!(importing.transfer(|t| t.get_busy()), "Reading…");
    importing.press("imp-cancel");
    assert_eq!(importing.dialog(), 0);
    importing.setup.settle();
    assert!(!importing.out().exists());
}

#[test]
fn a_cancel_while_writing_keeps_the_dialog_until_the_files_are_gone() {
    let importing = Importing::new();
    importing.choose(1, &importing.file("shop.json", POSTMAN));
    importing.press("imp-run");
    importing.one_job();
    assert_eq!(importing.transfer(|t| t.get_busy()), "Creating the files…");
    importing.press("imp-cancel");
    assert_eq!(importing.dialog(), 7);
    assert_eq!(importing.transfer(|t| t.get_busy()), "Cancelling…");
    importing.setup.settle();
    assert_eq!(importing.dialog(), 0);
    assert!(!importing.out().exists());
}

#[test]
fn closing_the_window_while_writing_stops_the_import() {
    let mut importing = Importing::new();
    importing.choose(1, &importing.file("shop.json", POSTMAN));
    importing.press("imp-run");
    importing.one_job();
    importing.setup.module.stop();
    importing.setup.desktop.run_jobs();
    assert!(!importing.out().exists());
}

#[test]
fn curl_opens_an_unsaved_tab() {
    let importing = Importing::new();
    assert!(!importing.transfer(|t| t.get_ready()));
    importing.setup.edit("import-curl", "wget x");
    importing.setup.act("imp-run", 0);
    assert_eq!(
        importing.transfer(|t| t.get_error()),
        "This is not a cURL command."
    );
    let command = "curl 'https://a.test/books' \\\n  --retry 3 -H 'Accept: text/plain'";
    importing.setup.edit("import-curl", command);
    assert!(
        importing
            .transfer(|t| t.get_command_note())
            .contains("--retry")
    );
    importing.setup.act("imp-run", 0);
    assert_eq!(importing.dialog(), 0);
    assert_eq!(
        importing.setup.data(|d| d.get_url()),
        "https://a.test/books"
    );
    assert!(
        importing
            .setup
            .data(|d| d.get_message())
            .contains("--retry")
    );
    assert!(!importing.out().exists());
    nothing_sent(&importing.setup);
}

#[test]
fn environments_alone_can_go_into_an_open_collection() {
    let importing = Importing::new();
    importing.choose(1, &importing.file("shop.json", POSTMAN));
    importing.setup.act("imp-run", 0);
    importing.click("http-report-open");

    importing.setup.act("import", 0);
    let env = importing.file("http-client.env.json", r#"{"staging": {"base": "x"}}"#);
    importing.choose(2, &env);
    importing.press("imp-run");
    importing.setup.data(|d| d.invoke_act("imp-into".into(), 1));
    assert_eq!(importing.transfer(|t| t.get_into()), 0, "not while it runs");
    importing.press("imp-cancel");
    importing.setup.settle();
    importing.setup.act("import", 0);
    importing.choose(2, &env);
    let choices: Vec<String> =
        importing.transfer(|t| t.get_into_choices().iter().map(Into::into).collect());
    assert_eq!(choices, ["A new collection", "Book shop"]);
    importing.setup.act("imp-into", 1);
    assert!(importing.transfer(|t| t.get_to_existing()));
    importing.setup.act("imp-run", 0);
    assert_eq!(
        importing.transfer(|t| t.get_report_summary()),
        "1 environment is now in Book shop."
    );
    let made = importing.out().join("book-shop/environments/staging.toml");
    assert!(made.is_file());
    assert_eq!(fs::read_dir(importing.out()).expect("folder").count(), 1);
}

#[test]
fn ctrl_i_and_the_sidebar_open_it_and_escape_gives_the_keyboard_back() {
    let importing = Importing::new();
    importing.setup.act("imp-cancel", 0);
    assert_eq!(importing.dialog(), 0);
    importing.setup.turn();
    importing.click("http-import");
    assert_eq!(importing.dialog(), 7);
    importing.setup.act("imp-cancel", 0);
    importing.setup.edit("url", "http://a.test/plain");
    importing.setup.act("ctrl-i", 0);
    assert_eq!(importing.dialog(), 7);
    assert!(!importing.setup.data(|d| d.get_var_focus()));
}
