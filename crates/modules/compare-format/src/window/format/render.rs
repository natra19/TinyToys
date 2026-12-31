//! Writes the state of the Format tab into `FormatData`.

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use tt_core::settings::{CompareTab, OutputView};

use super::{FORMATS, FormatTab, Outcome, State};
use crate::ui::{DuplicateRow, FormatData};
use crate::window::compute::{can_minify, has_tree};
use tt_format::{Error, Format, Indent, Note, Style};

const WAITING: &str = "The result appears here.";
const CHOOSE: &str = "Choose a format.";
const NO_INPUT: &str = "No input";
const FIX: &str = "Fix the input to see a result.";

/// Status kinds of the `.slint` file.
#[derive(Clone, Copy)]
enum Kind {
    Plain = 0,
    Valid = 1,
    Error = 2,
    Warning = 3,
}

/// What the result pane holds.
struct Shown {
    /// 0 message, 1 text, 2 tree.
    result: i32,
    message: String,
    hint: &'static str,
    is_error: bool,
}

impl Shown {
    fn message(message: impl Into<String>) -> Self {
        Self {
            result: 0,
            message: message.into(),
            hint: "",
            is_error: false,
        }
    }
}

fn shown(state: &State, has_tree_now: bool) -> Shown {
    match &state.outcome {
        Outcome::Empty | Outcome::Cancelled => Shown::message(WAITING),
        Outcome::Unknown => Shown::message(CHOOSE),
        Outcome::Failed(error) => Shown {
            hint: match error {
                Error::Syntax(_) => FIX,
                _ => "",
            },
            is_error: true,
            ..Shown::message(error.to_string())
        },
        Outcome::Ready(_) => {
            let tree = state.view == OutputView::Tree && state.format.is_some_and(has_tree);
            match &state.tree_error {
                Some(error) if tree => Shown::message(error.to_string()),
                _ => Shown {
                    result: if tree && has_tree_now { 2 } else { 1 },
                    ..Shown::message("")
                },
            }
        }
    }
}

fn status(state: &State, working: bool) -> (Kind, String) {
    if working {
        return (Kind::Plain, "Working…".to_owned());
    }
    match &state.outcome {
        // typed, not yet validated: nothing to say
        Outcome::Empty if state.stale => (Kind::Plain, String::new()),
        Outcome::Empty => (Kind::Plain, NO_INPUT.to_owned()),
        Outcome::Unknown => (Kind::Plain, CHOOSE.to_owned()),
        Outcome::Cancelled => (Kind::Plain, "Cancelled.".to_owned()),
        Outcome::Failed(error) => (Kind::Error, error.to_string()),
        Outcome::Ready(output) => {
            let lines = line_count(output.lines);
            match &output.note {
                Some(note @ Note::Doctype) => (Kind::Warning, note.message()),
                Some(note @ Note::SqlNotChecked) => {
                    (Kind::Plain, format!("{} · {lines}", note.message()))
                }
                Some(Note::Duplicates(_)) | None => {
                    let name = state.format.map_or("", Format::name);
                    (Kind::Valid, format!("Valid {name} · {lines}"))
                }
            }
        }
    }
}

/// The verdict in a few words and the line under it.
fn verdict(state: &State, working: bool) -> (String, String) {
    let name = || state.format.or(state.chosen).map(Format::name);
    let (kind, text) = status(state, working);
    if working || matches!(state.outcome, Outcome::Cancelled) {
        return (text, String::new());
    }
    match &state.outcome {
        Outcome::Empty | Outcome::Unknown | Outcome::Cancelled => (text, String::new()),
        Outcome::Failed(error) => {
            let title = match (error, name()) {
                (Error::Syntax(_), Some(name)) => format!("Invalid {name}"),
                (_, Some(name)) => name.to_owned(),
                (_, None) => "No result".to_owned(),
            };
            (title, text)
        }
        Outcome::Ready(output) => match (&output.note, kind, name()) {
            (Some(Note::Doctype | Note::SqlNotChecked), _, name) => {
                (name.unwrap_or_default().to_owned(), text)
            }
            (_, _, Some(name)) => (format!("Valid {name}"), line_count(output.lines)),
            _ => (text, String::new()),
        },
    }
}

fn line_count(lines: usize) -> String {
    match lines {
        1 => "1 line".to_owned(),
        count => format!("{} lines", thousands(count)),
    }
}

/// The count of duplicate keys and the listed ones.
fn duplicates(state: &State) -> (String, Vec<DuplicateRow>) {
    let Outcome::Ready(output) = &state.outcome else {
        return Default::default();
    };
    let Some(note @ Note::Duplicates(found)) = &output.note else {
        return Default::default();
    };
    let rows = found.listed.iter().map(|d| DuplicateRow {
        text: format!(
            "Duplicate key \"{}\" at line {}, column {} (first at line {})",
            d.key, d.at.line, d.at.column, d.first.line
        )
        .into(),
    });
    (note.message(), rows.collect())
}

/// `24002` as `24,002`.
fn thousands(count: usize) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn size(bytes: usize) -> String {
    match bytes {
        0 => String::new(),
        1 => "1 byte".to_owned(),
        2..1024 => format!("{bytes} bytes"),
        1024..1_048_576 => format!("{} KB", bytes.div_ceil(1024)),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// The toolbar: what is chosen and what this format allows.
fn choices(state: &State, data: &FormatData<'_>) {
    let auto = match state.format {
        Some(format) if state.chosen.is_none() => format!("Auto ({})", format.name()),
        _ => "Auto".to_owned(),
    };
    let formats = std::iter::once(SharedString::from(auto))
        .chain(FORMATS.iter().map(|f| SharedString::from(f.name())));
    data.set_formats(model(formats.collect()));
    let chosen = state
        .chosen
        .and_then(|c| FORMATS.iter().position(|&f| f == c));
    data.set_format(chosen.map_or(0, |i| i as i32 + 1));

    let format = state.chosen.or(state.format);
    let minify = format.is_none_or(can_minify);
    data.set_mode_enabled(minify);
    data.set_mode(i32::from(minify && state.style == Style::Minify));

    let yaml = format == Some(Format::Yaml);
    let mut indents: Vec<SharedString> = vec!["2 spaces".into(), "4 spaces".into()];
    if !yaml {
        indents.push("Tab".into());
    }
    data.set_indents(model(indents));
    data.set_indent(match state.indent {
        Indent::Two => 0,
        Indent::Four => 1,
        Indent::Tab if yaml => 0,
        Indent::Tab => 2,
    });

    let tree = format.is_none_or(has_tree);
    data.set_view_enabled(tree);
    data.set_view(i32::from(tree && state.view == OutputView::Tree));
}

impl FormatTab {
    pub(super) fn render(&self) {
        let Some(ui) = self.shell.ui.upgrade() else {
            return;
        };
        let data = ui.global::<FormatData<'_>>();
        let state = self.state.borrow();
        let working = self.shell.working(CompareTab::Format);
        choices(&state, &data);

        let shown = shown(&state, self.tree.has_tree());
        // the keyboard must not be lost with the view it is in
        if data.get_result() != shown.result && data.get_result() != 0 {
            ui.invoke_hold_keyboard();
        }
        data.set_result(shown.result);
        data.set_message(shown.message.into());
        data.set_hint(shown.hint.into());
        data.set_message_is_error(shown.is_error);
        data.set_ready(matches!(state.outcome, Outcome::Ready(_)) && !state.stale);

        let current = !state.stale && !working;
        let (kind, text) = status(&state, working);
        data.set_status_kind(kind as i32);
        data.set_status(text.into());
        let (title, detail) = verdict(&state, working);
        data.set_title(title.into());
        data.set_detail(detail.into());
        data.set_can_go_to_error(
            current && matches!(state.outcome, Outcome::Failed(Error::Syntax(_))),
        );
        data.set_working(working);
        let (count, rows) = if current {
            duplicates(&state)
        } else {
            Default::default()
        };
        data.set_duplicates(count.into());
        data.set_duplicate_first(rows.first().map(|r| r.text.clone()).unwrap_or_default());
        data.set_duplicates_open(state.duplicates_open);
        data.set_duplicate_rows(model(rows));
        data.set_size(size(self.pane.len()).into());
    }
}
