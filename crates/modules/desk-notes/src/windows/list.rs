//! The All notes window.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::SystemTime;

use slint::{CloseRequestResponse, ComponentHandle, Model, ModelRc, VecModel};
use tt_core::Appearance;
use tt_core::convert::LocalTime;
use tt_core::notes::matches;
use tt_win::clock::local_time;

use super::note::ui_color;
use super::outbox::Outbox;
use super::ui::{ListRowData, ListTab, NotesWindowUi, Tokens};
use super::{Guard, ListEvent, Row, native};

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The All notes window. Dropping it destroys the window.
pub struct AllNotesWindow {
    pub(super) inner: Rc<List>,
}

pub(super) struct List {
    pub(super) ui: NotesWindowUi,
    outbox: Rc<Outbox<ListEvent>>,
    notes: RefCell<Vec<Row>>,
    trash: RefCell<Vec<Row>>,
    days: Cell<u32>,
    model: Rc<VecModel<ListRowData>>,
    this: Weak<List>,
}

impl AllNotesWindow {
    pub fn open(
        appearance: &Appearance,
        guard: Guard,
        on_event: impl Fn(ListEvent) + 'static,
    ) -> Result<Self, slint::PlatformError> {
        let ui = NotesWindowUi::new()?;
        apply_theme(&ui, appearance);
        let model = Rc::new(VecModel::default());
        ui.set_rows(ModelRc::from(model.clone()));
        let inner = Rc::new_cyclic(|this| List {
            ui,
            outbox: Outbox::new(guard, on_event),
            notes: RefCell::default(),
            trash: RefCell::default(),
            days: Cell::new(30),
            model,
            this: this.clone(),
        });
        inner.wire();
        inner.render();
        inner.ui.show()?;
        inner.ui.invoke_focus_search();
        let dark = appearance.dark;
        native::when_made(inner.ui.clone_strong(), move |ui, handle| {
            native::join_surrogates(ui, handle);
            native::title_bar(ui.window(), dark);
            native::activate(ui.window());
        });
        Ok(Self { inner })
    }

    /// The notes, last edited first.
    pub fn set_rows(&self, rows: Vec<Row>) {
        *self.inner.notes.borrow_mut() = rows;
        self.inner.render();
    }

    /// The deleted notes and after how many days they go.
    pub fn set_trash(&self, rows: Vec<Row>, days: u32) {
        *self.inner.trash.borrow_mut() = rows;
        self.inner.days.set(days);
        self.inner.render();
    }

    pub fn set_appearance(&self, appearance: &Appearance) {
        apply_theme(&self.inner.ui, appearance);
        native::title_bar(self.inner.ui.window(), appearance.dark);
    }

    pub fn focus(&self) {
        self.inner.ui.window().set_minimized(false);
        native::activate(self.inner.ui.window());
        self.inner.ui.invoke_focus_search();
    }
}

impl Drop for AllNotesWindow {
    fn drop(&mut self) {
        self.inner.outbox.close();
        tt_ui::release_modifiers(self.inner.ui.window());
        if let Err(error) = self.inner.ui.hide() {
            tracing::warn!(%error, "All notes was not closed");
        }
    }
}

fn apply_theme(ui: &NotesWindowUi, appearance: &Appearance) {
    tt_ui::apply_theme!(ui, appearance);
}

/// `Today 14:05`, `26 Dec` or `26 Dec 2025`.
fn edited_text(edited: LocalTime, now: LocalTime) -> String {
    if (edited.year, edited.month, edited.day) == (now.year, now.month, now.day) {
        return format!("Today {:02}:{:02}", edited.hour, edited.minute);
    }
    let month = MONTHS[usize::from(edited.month.clamp(1, 12)) - 1];
    if edited.year == now.year {
        format!("{} {month}", edited.day)
    } else {
        format!("{} {month} {}", edited.day, edited.year)
    }
}

fn row_data(row: &Row, now: Option<LocalTime>) -> ListRowData {
    let edited = row
        .edited
        .and_then(local_time)
        .zip(now)
        .map(|(edited, now)| edited_text(edited, now));
    let progress = row.progress.map(|(done, total)| format!("{done}/{total}"));
    let title = if row.unreadable {
        "Can't read this note."
    } else if row.title.is_empty() {
        "Empty note"
    } else {
        &row.title
    };
    let state: Vec<&str> = [(row.open, "Open"), (row.pinned, "Pinned")]
        .into_iter()
        .filter_map(|(on, word)| on.then_some(word))
        .collect();
    ListRowData {
        id: row.id.to_string().into(),
        color: ui_color(row.color),
        title: title.into(),
        second: row.second.as_str().into(),
        meta: [progress, edited]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("  \u{b7}  ")
            .into(),
        state: state.join(" \u{b7} ").into(),
        unreadable: row.unreadable,
    }
}

impl List {
    fn shown(&self) -> std::cell::Ref<'_, Vec<Row>> {
        match self.ui.get_tab() {
            ListTab::Trash => self.trash.borrow(),
            ListTab::Notes => self.notes.borrow(),
        }
    }

    fn render(&self) {
        let now = local_time(SystemTime::now());
        let query = self.ui.get_query();
        let rows: Vec<ListRowData> = self
            .shown()
            .iter()
            .filter(|row| matches(&row.body, &query))
            .map(|row| row_data(row, now))
            .collect();
        let count = rows.len();
        for (at, row) in rows.into_iter().enumerate() {
            match self.model.row_data(at) {
                Some(old) if old == row => {}
                Some(_) => self.model.set_row_data(at, row),
                None => self.model.push(row),
            }
        }
        while self.model.row_count() > count {
            self.model.remove(self.model.row_count() - 1);
        }
        if self.ui.get_current() >= count as i32 {
            self.ui.set_current(count as i32 - 1);
        }
        let trash = self.ui.get_tab() == ListTab::Trash;
        let empty = if !query.is_empty() {
            format!("No notes match \"{query}\".")
        } else if trash {
            "Trash is empty.".into()
        } else {
            "No notes yet.".into()
        };
        self.ui.set_empty_text(empty.into());
        let info = if trash {
            format!("Notes are removed after {} days.", self.days.get())
        } else {
            String::new()
        };
        self.ui.set_info(info.into());
    }

    fn send(&self, id: &str, event: fn(tt_core::notes::NoteId) -> ListEvent) {
        if let Ok(id) = id.parse() {
            self.outbox.send(event(id));
        }
    }

    fn close(&self) {
        tt_ui::release_modifiers(self.ui.window());
        if let Err(error) = self.ui.hide() {
            tracing::warn!(%error, "All notes was not closed");
        }
        self.outbox.send(ListEvent::Closed);
    }

    /// Esc steps back: the question, the search, then the window.
    fn escape(&self) {
        if !self.ui.get_confirming().is_empty() {
            self.ui.set_confirming("".into());
        } else if !self.ui.get_query().is_empty() {
            self.ui.set_query("".into());
            self.render();
        } else {
            self.close();
            return;
        }
        self.ui.invoke_focus_search();
    }

    fn wire(&self) {
        let ui = &self.ui;
        let this = self.this.clone();
        let with = move |run: &dyn Fn(&List)| {
            if let Some(list) = this.upgrade() {
                list.outbox.run(|| run(&list));
            }
        };
        let w = with.clone();
        ui.on_query_edited(move || {
            w(&|l| {
                l.ui.set_confirming("".into());
                l.ui.set_current(-1);
                l.render();
            });
        });
        let w = with.clone();
        ui.on_tab_requested(move |tab| {
            w(&|l| {
                l.ui.set_tab(tab);
                l.ui.set_confirming("".into());
                l.ui.set_current(-1);
                l.render();
            });
        });
        let w = with.clone();
        ui.on_new_note(move || w(&|l| l.outbox.send(ListEvent::New)));
        let w = with.clone();
        ui.on_settings_requested(move || w(&|l| l.outbox.send(ListEvent::Settings)));
        let w = with.clone();
        ui.on_open(move |id| {
            w(&|l| {
                // a note in Trash is restored before it opens
                if l.ui.get_tab() == ListTab::Notes {
                    l.send(&id, ListEvent::Open);
                }
            });
        });
        let w = with.clone();
        ui.on_open_first(move || {
            w(&|l| {
                if l.ui.get_tab() == ListTab::Notes
                    && let Some(first) = l.model.row_data(0)
                {
                    l.send(&first.id, ListEvent::Open);
                }
            });
        });
        self.wire_rows();
        let w = with.clone();
        ui.on_escape(move || w(&List::escape));
        let this = self.this.clone();
        ui.window().on_close_requested(move || {
            if let Some(list) = this.upgrade() {
                list.outbox.send(ListEvent::Closed);
            }
            CloseRequestResponse::HideWindow
        });
    }

    /// The actions of a row.
    fn wire_rows(&self) {
        let ui = &self.ui;
        let this = self.this.clone();
        let with = move |run: &dyn Fn(&List)| {
            if let Some(list) = this.upgrade() {
                list.outbox.run(|| run(&list));
            }
        };
        let w = with.clone();
        ui.on_delete(move |id| w(&|l| l.send(&id, ListEvent::Delete)));
        let w = with.clone();
        ui.on_restore(move |id| w(&|l| l.send(&id, ListEvent::Restore)));
        let w = with.clone();
        ui.on_ask(move |id| w(&|l| l.ui.set_confirming(id.clone())));
        let w = with.clone();
        ui.on_confirm(move |id| {
            w(&|l| {
                l.ui.set_confirming("".into());
                l.send(&id, ListEvent::DeleteForever);
                l.ui.invoke_focus_search();
            });
        });
        let w = with.clone();
        ui.on_cancel(move || {
            w(&|l| {
                l.ui.set_confirming("".into());
                l.ui.invoke_focus_search();
            });
        });
    }
}
