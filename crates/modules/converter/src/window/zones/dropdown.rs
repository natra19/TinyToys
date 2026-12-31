//! The add-place dropdown and the help popover.

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use tt_core::settings::Place;

use super::State;
use crate::search::{Entry, Results, search};
use crate::ui::{DropdownRow, ZonesData};

impl State {
    fn data(&self, with: impl FnOnce(ZonesData<'_>)) {
        if let Some(ui) = self.ui.upgrade() {
            with(ui.global::<ZonesData<'_>>());
        }
    }

    pub(super) fn open_dropdown(&mut self, typed: &str) {
        self.data(|data| {
            data.set_query(typed.into());
            data.set_help_open(false);
        });
        self.filter(typed);
        self.data(|data| data.set_dropdown_open(true));
    }

    pub(super) fn filter(&mut self, query: &str) {
        let Results {
            entries,
            highlight,
            message,
        } = search(query, self.host.now(), self.moment(), self.places.list());
        let rows: Vec<DropdownRow> = entries
            .iter()
            .enumerate()
            .map(|(index, entry)| row(index, entry))
            .collect();
        self.results = entries;
        self.data(|data| {
            data.set_results(ModelRc::new(VecModel::from(rows)));
            data.set_highlight(highlight.map_or(0, |i| i as i32));
            data.set_empty_text(message.unwrap_or_default().into());
        });
    }

    /// A place already listed is selected, not added twice.
    pub(super) fn accept(&mut self, index: i32) {
        let Some(entry) = usize::try_from(index)
            .ok()
            .and_then(|i| self.results.get(i))
        else {
            return;
        };
        let place = Place {
            name: entry.name.clone(),
            zone: entry.zone.clone(),
        };
        let before = self.places.list().len();
        match self.places.add(place) {
            Ok(added) => {
                self.selected = added;
                if self.places.list().len() != before {
                    self.persist();
                }
                self.render();
                self.reveal();
            }
            Err(full) => self.host.toast(&full.to_string(), ""),
        }
    }

    /// `to_button`: the keyboard goes back to the button; else the list takes it, without a ring.
    pub(super) fn close_dropdown(&mut self, to_button: bool) {
        self.data(|data| {
            data.set_dropdown_open(false);
            if to_button {
                data.set_add_focus(data.get_add_focus() + 1);
            } else {
                data.set_list_focus_quiet(data.get_list_focus_quiet() + 1);
            }
        });
    }

    pub(super) fn focus_list(&self) {
        self.data(|data| data.set_list_focus(data.get_list_focus() + 1));
    }

    fn reveal(&self) {
        self.data(|data| data.set_reveal(data.get_reveal() + 1));
    }

    pub(super) fn close_overlays(&mut self) {
        self.data(|data| {
            data.set_dropdown_open(false);
            data.set_help_open(false);
        });
    }

    /// The dropdown first, then the help popover.
    pub(super) fn escape(&mut self) -> bool {
        let Some(ui) = self.ui.upgrade() else {
            return false;
        };
        let data = ui.global::<ZonesData<'_>>();
        if data.get_dropdown_open() {
            self.close_dropdown(true);
        } else if data.get_help_open() {
            data.set_help_open(false);
        } else {
            return false;
        }
        true
    }
}

fn row(index: usize, entry: &Entry) -> DropdownRow {
    let added = entry.added.is_some();
    let spoken: Vec<&str> = [&entry.name, &entry.country, &entry.offset, &entry.time]
        .into_iter()
        .map(String::as_str)
        .filter(|part| !part.is_empty())
        .collect();
    let mut label = spoken.join(", ");
    if added {
        label.push_str(", added");
    }
    let detail_before = match &entry.abbreviation {
        Some(short) => format!("{short} · {}", entry.country_parts.before).into(),
        None => SharedString::from(&entry.country_parts.before),
    };
    DropdownRow {
        header: entry.heading.unwrap_or_default().into(),
        name_before: (&entry.name_parts.before).into(),
        name_match: (&entry.name_parts.matched).into(),
        name_after: (&entry.name_parts.after).into(),
        detail_before,
        detail_match: (&entry.country_parts.matched).into(),
        detail_after: (&entry.country_parts.after).into(),
        note: (&entry.offset).into(),
        note_match: entry.offset_matched,
        value: (&entry.time).into(),
        checked: added,
        label: label.into(),
        id: format!("place-result-{index}").into(),
    }
}
