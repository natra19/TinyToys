//! The card and the add picker.

use std::rc::Rc;

use slint::{ComponentHandle, Model, ModelRc, VecModel};
use tt_core::quick_access::Target;
use tt_core::quick_access::text;
use tt_win::shell_items::ShellTarget;

use super::{Cache, PICKER_ICON, action_icon, generic_icon, icon_px, small, tool_hue};
use crate::host::ToolState;
use crate::state::{Apps, Card, Entry, State};
use crate::ui::{CardData, Hue, Icons, PickRow, Pk, Qa, QuickWindow, WindowRow};

pub(super) fn render(ui: &QuickWindow, state: &State, icons: &Cache, scale: f32, writable: bool) {
    render_card(ui, state, icons, scale, writable);
    render_picker(ui, state, icons, scale);
}

fn render_card(ui: &QuickWindow, state: &State, icons: &Cache, scale: f32, writable: bool) {
    let qa = ui.global::<Qa>();
    let Some(card) = state.card_text(writable) else {
        if qa.get_card().shown {
            qa.set_card(CardData::default());
        }
        return;
    };
    let windows: Vec<WindowRow> = card
        .windows
        .into_iter()
        .map(|(title, minimized)| WindowRow {
            title: title.into(),
            minimized,
        })
        .collect();
    // the app's icon in front of each title (drawn at `Tokens.icon-size` = 20 logical px)
    let icon = match &state.card {
        Some(Card::Windows { target, .. }) => {
            let size = icon_px(PICKER_ICON, scale);
            let found = icons.get(&(target.clone(), size));
            Some(found.map_or_else(
                || {
                    let shown = Target::App(String::new());
                    (generic_icon(&ui.global::<Icons>(), &shown), true)
                },
                |picture| (picture.image.clone(), false),
            ))
        }
        _ => None,
    };
    let (icon, colorize) = icon.unwrap_or_default();
    let data = CardData {
        shown: true,
        title: card.title.into(),
        body: card.body.into(),
        primary: card.primary.into(),
        remove: card.remove.into(),
        windows: Rc::new(VecModel::from(windows)).into(),
        icon,
        colorize,
    };
    // a redraw while the card is up must not start its focus over
    let now = qa.get_card();
    if !now.shown || now.title != data.title {
        qa.set_card(data);
    }
}

fn render_picker(ui: &QuickWindow, state: &State, icons: &Cache, scale: f32) {
    let pk = ui.global::<Pk>();
    let Some(picker) = &state.picker else {
        if pk.get_shown() {
            pk.set_shown(false);
            pk.set_rows(ModelRc::default());
        }
        return;
    };
    let entries = picker.entries();
    let rows = picker_rows(ui, state, &entries, icons, scale);
    let selected = picker.selected.min(entries.len().saturating_sub(1));
    // the headings are rows too
    let at = rows.iter().position(|row| row.index == small(selected));
    set_model(&pk, rows);
    pk.set_selected(small(selected));
    pk.set_selected_row(at.map_or(-1, small));
    let targets = state.targets();
    let groups: Vec<slint::SharedString> = targets
        .iter()
        .map(|(_, name)| name.as_str().into())
        .collect();
    if pk.get_groups().iter().collect::<Vec<_>>() != groups {
        pk.set_groups(ModelRc::new(VecModel::from(groups)));
    }
    let target = targets
        .iter()
        .position(|(group, _)| *group == picker.target);
    pk.set_target(small(target.unwrap_or(0)));
    pk.set_locating(picker.replace.is_some());
    pk.set_status(match picker.apps {
        Apps::Reading => "Reading installed appsâ€¦".into(),
        Apps::Failed => text::APPS_FAILED.into(),
        Apps::Ready(_) => "".into(),
    });
    let nothing = entries.is_empty() && !matches!(picker.apps, Apps::Reading);
    pk.set_nothing(if nothing {
        text::nothing_matches(picker.query.trim()).into()
    } else {
        "".into()
    });
    pk.set_nothing_body(text::PICKER_NOTHING_MATCHES_BODY.into());
    pk.set_shown(true);
}

fn set_model(pk: &Pk<'_>, rows: Vec<PickRow>) {
    let model = pk.get_rows();
    let now: Vec<PickRow> = model.iter().collect();
    if now != rows {
        pk.set_rows(ModelRc::new(VecModel::from(rows)));
    }
}

fn picker_rows(
    ui: &QuickWindow,
    state: &State,
    entries: &[Entry<'_>],
    icons: &Cache,
    scale: f32,
) -> Vec<PickRow> {
    let glyphs = ui.global::<Icons>();
    let size = icon_px(PICKER_ICON, scale);
    let mut rows = Vec::new();
    let mut section = "";
    for (index, entry) in entries.iter().enumerate() {
        let title = match entry {
            Entry::Action(_) => "Tool actions",
            Entry::App(_) => "Apps",
        };
        if section != title {
            section = title;
            rows.push(PickRow {
                heading: true,
                name: title.into(),
                index: -1,
                ..PickRow::default()
            });
        }
        let item = entry.item();
        let added = state.editor.has(&item);
        let (icon, ink, colorize, note) = match entry {
            Entry::Action(action) => {
                let off = state.tool(action.module()) != ToolState::On;
                let note = if off { "Tool off" } else { "" };
                let glyph = action_icon(&glyphs, *action);
                (glyph, tool_hue(action.module()), true, note)
            }
            Entry::App(app) => {
                let target = ShellTarget::App(app.app_id.clone());
                let loaded = icons
                    .get(&(target, size))
                    .map(|picture| picture.image.clone());
                let generic = loaded.is_none();
                let image = loaded
                    .unwrap_or_else(|| generic_icon(&glyphs, &Target::App(app.app_id.clone())));
                (image, Hue::Neutral, generic, "")
            }
        };
        rows.push(PickRow {
            heading: false,
            name: entry.name().into(),
            note: note.into(),
            added,
            icon,
            ink,
            colorize,
            index: small(index),
        });
    }
    rows
}
