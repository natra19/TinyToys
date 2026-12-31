//! The lines of the lists, the letter strip, and what stands in place of an empty view.

use slint::ComponentHandle;
use tt_core::quick_access::Target;
use tt_core::quick_access::text::{self, ItemState};

use super::{Cache, ROW_ICON, View, icon_px, picture, set_rows};
use crate::state::{DirState, Row, State, Tab};
use crate::ui::{Icons, LetterData, Qa, QuickWindow, RowData};

impl View {
    pub(super) fn render_lists(&self, ui: &QuickWindow, state: &State, icons: &Cache, scale: f32) {
        let qa = ui.global::<Qa>();
        let glyphs = ui.global::<Icons>();
        let side = icon_px(ROW_ICON, scale);
        let lines = if state.listing() {
            state.rows()
        } else {
            Vec::new()
        };
        let mut n = 0;
        let rows: Vec<RowData> = lines
            .iter()
            .map(|row| {
                let selected = row.sel().is_some() && row.sel() == state.selected;
                match row {
                    Row::Heading(name, letter) => RowData {
                        heading: true,
                        letter: *letter,
                        name: name.as_str().into(),
                        ..RowData::default()
                    },
                    Row::Pin { at, folder } => {
                        n += 1;
                        let Some(item) = state.item(*at) else {
                            return RowData::default();
                        };
                        let kind = state.item_state(item);
                        let (icon, _, colorize) =
                            picture(&glyphs, state, &item.target, icons, side);
                        let group = &state.board().groups[at.group].name;
                        let name = item.display_name();
                        RowData {
                            name: name.into(),
                            detail: folder.clone().unwrap_or_default().into(),
                            icon,
                            colorize,
                            selected,
                            pinned: true,
                            running: kind == ItemState::Running,
                            id: format!("qa-item-{}-{}", at.group, at.item).into(),
                            accessible: text::accessible_name(name, group, kind).into(),
                            pin_id: format!("qa-pin-{}", n - 1).into(),
                            pin_label: format!("Show {name} in Pinned").into(),
                            badge: match kind {
                                ItemState::ToolOff => "Off".into(),
                                ItemState::Missing => "Missing".into(),
                                _ => Default::default(),
                            },
                            ..RowData::default()
                        }
                    }
                    Row::App {
                        app_id,
                        name,
                        detail,
                        time,
                        pinned,
                        running,
                    } => {
                        n += 1;
                        let target = Target::App(app_id.clone());
                        let (icon, _, colorize) = picture(&glyphs, state, &target, icons, side);
                        let pin_label = if *pinned {
                            format!("Show {name} in Pinned")
                        } else {
                            format!("Pin {name}")
                        };
                        RowData {
                            name: name.as_str().into(),
                            detail: detail.as_str().into(),
                            time: time.as_str().into(),
                            icon,
                            colorize,
                            selected,
                            pinned: *pinned,
                            running: *running,
                            id: format!("qa-row-{}", n - 1).into(),
                            accessible: accessible_row(name, detail, time, *running).into(),
                            pin_id: format!("qa-pin-{}", n - 1).into(),
                            pin_label: pin_label.into(),
                            ..RowData::default()
                        }
                    }
                }
            })
            .collect();
        set_rows(&self.rows, rows);
        let all = state.tab == Tab::All && !state.filtering();
        let letters = state
            .directory()
            .filter(|_| all)
            .map_or_else(Vec::new, |d| {
                let letters = d.letters.iter();
                letters
                    .map(|l| LetterData {
                        letter: l.letter.to_string().into(),
                        enabled: l.enabled,
                    })
                    .collect()
            });
        set_rows(&self.letters, letters);
        let count = state.directory().filter(|_| all).map(|d| d.apps.len());
        qa.set_count(
            count
                .map_or_else(String::new, |n| format!("{n} apps"))
                .into(),
        );
        let recent = state.tab == Tab::Recent && !state.filtering();
        qa.set_recent_on(recent && state.recent_on);
        qa.set_recent_clear(recent && state.recent_on && !state.launches.is_empty());
        render_empty(&qa, state, lines.is_empty());
    }
}

/// What a line of an installed app is called.
fn accessible_row(name: &str, detail: &str, time: &str, running: bool) -> String {
    let mut text = name.to_owned();
    for part in [detail, time, if running { "running" } else { "" }] {
        if !part.is_empty() {
            text += ", ";
            text += part;
        }
    }
    text
}

fn render_empty(qa: &Qa<'_>, state: &State, no_lines: bool) {
    let mut title = String::new();
    let mut body = "";
    let mut action = "";
    let mut invite = false;
    if state.filtering() {
        if no_lines && state.rail_stops().is_empty() {
            match state.apps {
                DirState::Reading => title = text::SEARCHING_APPS.to_owned(),
                DirState::Failed => {
                    title = text::nothing_matches(state.query.trim());
                    body = text::SEARCH_APPS_FAILED_BODY;
                    action = "Retry";
                }
                _ => {
                    title = text::nothing_matches(state.query.trim());
                    body = text::NOTHING_MATCHES_BODY;
                }
            }
        }
    } else if state.tab == Tab::Recent && !state.recent_on {
        title = text::RECENT_OFF_TITLE.to_owned();
        body = text::RECENT_OFF_BODY;
        action = "Turn on";
    } else if state.tab != Tab::Pinned {
        match &state.apps {
            DirState::Unread | DirState::Reading => title = text::READING_APPS.to_owned(),
            DirState::Failed => {
                title = text::APPS_FAILED.to_owned();
                action = "Retry";
            }
            DirState::Ready(_) if !no_lines => {}
            DirState::Ready(_) if state.tab == Tab::All => {
                title = text::NO_INSTALLED_APPS.to_owned();
            }
            DirState::Ready(_) => {
                title = text::RECENT_EMPTY_TITLE.to_owned();
                body = text::RECENT_EMPTY_BODY;
            }
        }
    } else if state.board().tile_count() == 0 {
        if state.importing {
            title = text::IMPORTING.to_owned();
        } else {
            let (heading, message) = text::INVITE;
            title = heading.to_owned();
            body = message;
            invite = true;
        }
    }
    qa.set_empty_title(title.into());
    qa.set_empty_body(body.into());
    qa.set_empty_action(action.into());
    qa.set_empty_invite(invite);
}
