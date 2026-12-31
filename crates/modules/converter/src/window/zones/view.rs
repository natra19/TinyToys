//! Writes the list, the fields, the banner and the overlap sentence to the window. Only rows
//! that changed are written, so that a drag keeps its rows.

use std::rc::Rc;

use jiff::Timestamp;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use super::{Problem, State};
use crate::ui::{ZoneCell, ZoneGroup, ZoneRow, ZonesData};
use crate::zones::{CellState, Row, View, view};

/// What the window holds now.
#[derive(Default)]
pub(super) struct Shown {
    rows: Rc<VecModel<ZoneRow>>,
    source: Vec<Row>,
    names: Vec<SharedString>,
    /// The start of each column.
    pub(super) starts: Vec<Timestamp>,
}

impl Shown {
    pub(super) fn model(&self) -> ModelRc<ZoneRow> {
        ModelRc::from(self.rows.clone())
    }

    fn write(&mut self, rows: Vec<Row>) {
        for (index, row) in rows.iter().enumerate() {
            let old = self.source.get(index);
            if old == Some(row) {
                continue;
            }
            let previous = self.rows.row_data(index);
            let mut new = zone_row(row);
            // the same hours keep their models, and with them their elements
            if let (Some(old), Some(previous)) = (old, previous) {
                if old.cells == row.cells && old.groups == row.groups {
                    new.cells = previous.cells;
                    new.groups = previous.groups;
                }
                self.rows.set_row_data(index, new);
            } else {
                self.rows.push(new);
            }
        }
        while self.rows.row_count() > rows.len() {
            self.rows.remove(rows.len());
        }
        self.source = rows;
    }
}

fn zone_row(row: &Row) -> ZoneRow {
    let groups: Vec<ZoneGroup> = row
        .groups
        .iter()
        .map(|group| ZoneGroup {
            start: group.start as i32,
            length: group.len as i32,
            state: match group.state {
                CellState::Working => 0,
                CellState::Awake => 1,
                CellState::Night => 2,
            },
            weekend: group.weekend,
        })
        .collect();
    let working = |column: usize| {
        row.groups
            .iter()
            .any(|g| g.state == CellState::Working && (g.start..g.start + g.len).contains(&column))
    };
    let cells: Vec<ZoneCell> = row
        .cells
        .iter()
        .enumerate()
        .map(|(column, cell)| ZoneCell {
            label: (&cell.label).into(),
            narrow: (&cell.narrow_label).into(),
            midnight: cell.midnight,
            working: working(column),
        })
        .collect();
    let day = if row.day_shift.is_empty() {
        String::new()
    } else {
        format!(" ({})", row.day_shift)
    };
    let tip_day = if row.day_shift.is_empty() {
        String::new()
    } else {
        format!(" · {}", row.day_shift)
    };
    let weekend = if row.weekend { ", weekend" } else { "" };
    ZoneRow {
        name: (&row.name).into(),
        home: row.is_home,
        daytime: daytime(&row.time),
        time: (&row.time).into(),
        meta: format!("{} · {}", row.date, row.relation).into(),
        tooltip: format!("{} ({}) · {}{tip_day}", row.name, row.zone, row.offset).into(),
        spoken: format!(
            "{}, {}, {}{day}, {}, {}{weekend}",
            row.name, row.time, row.date, row.offset, row.relation
        )
        .into(),
        groups: ModelRc::new(VecModel::from(groups)),
        cells: ModelRc::new(VecModel::from(cells)),
    }
}

/// Whether an `HH:MM` clock shows the sun: 07:00 up to 22:00.
fn daytime(time: &str) -> bool {
    let hour = time.split(':').next().and_then(|h| h.parse::<u8>().ok());
    hour.is_some_and(|hour| (7..22).contains(&hour))
}

/// `Everyone is working `, the times, ` Hanoi time`: the times are written strong.
fn sentence(view: &View, home: &str) -> [String; 3] {
    if view.working.is_empty() {
        return [view.overlap.clone(), String::new(), String::new()];
    }
    let times: Vec<String> = view
        .working
        .iter()
        .map(|range| format!("{} to {}", range.from, range.to))
        .collect();
    [
        "Everyone is working ".to_owned(),
        times.join(" and "),
        format!(" {home} time"),
    ]
}

impl State {
    pub(super) fn render(&mut self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let data = ui.global::<ZonesData<'_>>();
        let moment = self.moment();
        let mut view = view(&self.places, moment, self.work);
        let [lead, times, tail] = sentence(&view, &self.places.home().name);
        data.set_overlap((&view.overlap).into());
        data.set_overlap_lead(lead.into());
        data.set_overlap_times(times.into());
        data.set_overlap_tail(tail.into());
        data.set_columns(view.cell_starts.len() as i32);
        data.set_column(view.selected as i32);
        data.set_home_time((&view.home_time).into());
        data.set_selected(self.selected as i32);
        self.shown.write(std::mem::take(&mut view.rows));
        self.shown.starts = view.cell_starts;

        let names: Vec<SharedString> = self
            .places
            .list()
            .iter()
            .map(|p| (&p.name).into())
            .collect();
        if names != self.shown.names {
            self.shown.names = names.clone();
            data.set_names(ModelRc::new(VecModel::from(names)));
        }
        let zone_in = self.zone_in();
        data.set_zone_in(zone_in as i32);

        let (banner, choices) = match &self.problem {
            None => (SharedString::new(), Vec::new()),
            Some((_, Problem::Invalid(reason))) => (reason.into(), Vec::new()),
            Some((_, Problem::Choose(choice))) => (
                (&choice.message).into(),
                choice.options.iter().map(|o| (&o.label).into()).collect(),
            ),
        };
        data.set_banner(banner);
        data.set_choices(ModelRc::new(VecModel::<SharedString>::from(choices)));

        // typed text stays until it is applied or dropped
        if self.problem.is_none() {
            let zone = crate::zone(&self.places.list()[zone_in].zone);
            let local = moment.to_zoned_datetime(zone.unwrap_or(jiff::tz::TimeZone::UTC));
            if !self.dirty[0] {
                data.set_date(local.strftime("%Y-%m-%d").to_string().into());
            }
            if !self.dirty[1] {
                data.set_time(local.strftime("%H:%M").to_string().into());
            }
        }
    }
}
