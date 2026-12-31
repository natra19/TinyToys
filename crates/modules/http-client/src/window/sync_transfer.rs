//! Pushes the Import dialog, the report and the Export dialog into the window.

use slint::ComponentHandle;

use super::Inner;
use super::exporting::ExportForm;
use super::importing::{ImportForm, Phase, ReportForm};
use super::sync::{line_numbers, strings, update};
use crate::transfer::report::NO_SCRIPTS;
use crate::transfer::report::capped;
use crate::transfer::source::Kind;
use crate::trust::text;
use crate::ui::{LeftRow, TransferData};

/// Characters of a path shown in its box; the end is what tells files apart.
const PATH: usize = 46;

fn shown_path(path: &std::path::Path) -> String {
    let full = path.to_string_lossy();
    let full = full.strip_prefix(r"\\?\").unwrap_or(&full);
    let line = text::shown(full, 1_000);
    let count = line.chars().count();
    if count <= PATH {
        return line;
    }
    let tail: String = line.chars().skip(count - (PATH - 1)).collect();
    format!("…{tail}")
}

fn rows<'a>(rows: impl Iterator<Item = (&'a str, &'a str)>) -> Vec<LeftRow> {
    rows.map(|(at, what)| LeftRow {
        at: at.into(),
        what: what.into(),
    })
    .collect()
}

impl Inner {
    pub(crate) fn sync_import(&self, form: &ImportForm) {
        let data = self.ui.global::<TransferData<'_>>();
        data.set_kind(form.kind.index() as i32);
        data.set_command(form.command.as_str().into());
        data.set_command_lines(line_numbers(&form.command).into());
        data.set_command_note(form.command_note.as_str().into());
        let source = form.source();
        data.set_source(source.map(shown_path).unwrap_or_default().into());
        data.set_save_in(
            form.parent
                .as_deref()
                .map(shown_path)
                .unwrap_or_default()
                .into(),
        );
        let ask_where = form.environments_only
            && !form.open.is_empty()
            && !matches!(form.kind, Kind::Curl | Kind::Bruno);
        let choices = ask_where.then(|| {
            std::iter::once("A new collection".to_owned())
                .chain(form.open.iter().map(|(_, name)| text::name(name)))
        });
        data.set_into_choices(strings(choices.into_iter().flatten()));
        data.set_into(form.into as i32);
        data.set_to_existing(form.existing().is_some());
        data.set_hint(form.kind.hint().into());
        data.set_busy(
            match form.phase {
                Phase::Idle => "",
                Phase::Reading => "Reading…",
                Phase::Writing => "Creating the files…",
                Phase::Cancelling => "Cancelling…",
            }
            .into(),
        );
        data.set_error(form.error.as_str().into());
        data.set_ready(form.ready());
    }

    pub(crate) fn sync_report(&self, form: &ReportForm) {
        let data = self.ui.global::<TransferData<'_>>();
        let shown = &form.shown;
        data.set_report_title(shown.title.as_str().into());
        data.set_report_summary(shown.summary.as_str().into());
        data.set_report_notes(shown.notes.join("\n").into());
        update(
            &self.models.report,
            rows(shown.rows.iter().map(|(a, b)| (a.as_str(), b.as_str()))),
        );
        data.set_report_more(match shown.more {
            0 => "".into(),
            n => format!("And {n} more, not listed.").into(),
        });
        data.set_scripts(if shown.scripts { NO_SCRIPTS } else { "" }.into());
    }

    pub(crate) fn sync_export(&self, form: &ExportForm) {
        let data = self.ui.global::<TransferData<'_>>();
        data.set_export_title(format!("Export {}", text::name(&form.name)).into());
        data.set_format(i32::from(
            form.format == crate::transfer::export::Format::Http,
        ));
        data.set_target(
            form.target
                .as_ref()
                .map(|(path, _)| shown_path(path))
                .unwrap_or_default()
                .into(),
        );
        data.set_secrets(form.secrets);
        let left: Vec<(String, String)> = form
            .preview
            .iter()
            .flat_map(|export| &export.left_out)
            .map(|entry| {
                let at = if entry.at.is_empty() {
                    "Everywhere".to_owned()
                } else {
                    text::shown(&entry.at, 120)
                };
                (at, text::shown(&entry.what, 200))
            })
            .collect();
        update(
            &self.models.export,
            rows(left.iter().map(|(a, b)| (a.as_str(), b.as_str()))),
        );
        data.set_left_title(
            match (&form.preview, left.len()) {
                (None, _) if form.error.is_empty() => "Looking at what will be left out…",
                (None, _) => "",
                (Some(_), 0) => "Nothing will be left out.",
                (Some(_), _) => "Will be left out:",
            }
            .into(),
        );
        let mut note = "Text typed into a body is exported as typed, secrets included.".to_owned();
        if form.unsaved {
            note.push_str(" Unsaved changes in open tabs are not exported.");
        }
        let too_large = form.preview.as_ref().is_some_and(|export| {
            export
                .files
                .iter()
                .any(|file| file.bytes.len() > tt_http::import::MAX_INPUT)
        });
        if too_large {
            note.push_str(" This file is larger than TinyToys can import again.");
        }
        data.set_export_note(note.into());
        data.set_replace(if form.replace.is_empty() {
            "".into()
        } else {
            format!(
                "Already beside it and will be replaced: {}.",
                capped(form.replace.iter().map(|name| text::name(name)).collect())
            )
            .into()
        });
        data.set_error(form.error.as_str().into());
        data.set_ready(form.ready());
        data.set_busy(if form.writing { "Saving…" } else { "" }.into());
    }
}
