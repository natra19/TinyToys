//! The load state as the structs of the window.

use std::cell::RefCell;
use std::rc::Rc;

use slint::{ComponentHandle, ModelRc, VecModel};
use tt_core::perf::system::SectionId;

use super::Models;
use crate::system::overview::{self, TileContent};
use crate::system::state::{SectionState, SystemState};
use crate::system::view::{Group, groups, is_hidden, offers_device_manager, vendor_disk_blocked};
use crate::ui::{PerfWindow, SysBlock, SysData, SysEntry, SysRow, SysTile};
use crate::window::performance::sync;

/// The blocks of the page. Each holds a model of its own, so what was last drawn is kept to
/// rebuild only when something changed.
#[derive(Default)]
pub(super) struct Blocks {
    model: Rc<VecModel<SysBlock>>,
    drawn: RefCell<Vec<Group>>,
}

impl Blocks {
    pub(super) fn model(&self) -> ModelRc<SysBlock> {
        self.model.clone().into()
    }

    fn show(&self, groups: Vec<Group>) {
        if *self.drawn.borrow() == groups {
            return;
        }
        self.model
            .set_vec(groups.iter().map(block).collect::<Vec<_>>());
        self.drawn.replace(groups);
    }
}

fn block(group: &Group) -> SysBlock {
    let rows: Vec<SysRow> = group
        .rows
        .iter()
        .map(|row| SysRow {
            label: row.label.as_str().into(),
            value: row.value.as_str().into(),
            used: row.used.unwrap_or(-1.0),
        })
        .collect();
    SysBlock {
        title: group.title.clone().unwrap_or_default().into(),
        rows: Rc::new(VecModel::from(rows)).into(),
        note: group.note.as_ref().map_or("", |note| &note.0).into(),
        missing: group.missing_line(false).unwrap_or_default().into(),
    }
}

/// The overview, then every section.
pub(super) fn entries(state: &SystemState) -> Vec<SysEntry> {
    let overview = SysEntry {
        id: "overview".into(),
        title: overview::TITLE.into(),
        hidden: false,
    };
    let sections = SectionId::ALL.into_iter().map(|id| SysEntry {
        id: id.id().into(),
        title: id.title().into(),
        hidden: state.get(id).data().is_some_and(is_hidden),
    });
    std::iter::once(overview).chain(sections).collect()
}

/// The number of a section's page.
fn number(id: SectionId) -> i32 {
    id as i32 + 1
}

/// Brings the shown page up to date.
pub(super) fn page(state: &SystemState, page: Option<SectionId>, models: &Models, ui: &PerfWindow) {
    let data = ui.global::<SysData<'_>>();
    let Some(id) = page else {
        let overview = overview::overview(state);
        sync(
            &models.tiles,
            overview.tiles.into_iter().map(tile).collect(),
        );
        models.blocks.show(Vec::new());
        data.set_current(0);
        data.set_id("overview".into());
        data.set_heading(overview.title.into());
        data.set_subheading(overview.subtitle.into());
        data.set_state(1);
        data.set_vendor_disk(false);
        data.set_device_manager(false);
        return;
    };
    let current = state.get(id);
    let section = current.data();
    models.blocks.show(section.map(groups).unwrap_or_default());
    data.set_current(number(id));
    data.set_id(id.id().into());
    data.set_heading(id.title().into());
    data.set_subheading("".into());
    data.set_state(match (section, current) {
        (Some(_), _) => 1,
        (None, SectionState::Failed(_)) => 2,
        (None, _) => 0,
    });
    data.set_vendor_disk(section.is_some_and(vendor_disk_blocked));
    data.set_device_manager(section.is_some_and(offers_device_manager));
}

fn tile(tile: overview::Tile) -> SysTile {
    let base = SysTile {
        page: number(tile.id),
        title: tile.title.into(),
        used: -1.0,
        ..SysTile::default()
    };
    match tile.content {
        TileContent::Facts {
            lines,
            details,
            warning,
            used,
        } => {
            let (line, detail) = (lines.join("\n"), details.join("\n"));
            let spoken = [lines, details].concat().join(", ");
            SysTile {
                label: format!("{}: {spoken}", tile.title).into(),
                line: line.into(),
                detail: detail.into(),
                warning,
                used: used.unwrap_or(-1.0),
                ..base
            }
        }
        TileContent::State(message) => SysTile {
            label: format!("{}: {message}", tile.title).into(),
            message: message.into(),
            ..base
        },
    }
}
