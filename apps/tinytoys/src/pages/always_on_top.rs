//! Data and callbacks of the groups in `ui/pages/always-on-top.slint`.

use std::rc::Rc;

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use tt_core::Settings;
use tt_core::settings::{AlwaysOnTop, BorderColor};

use crate::app::App;
use crate::ui::{AlwaysOnTopState, MainWindow, PinnedItem};

const CUSTOM: i32 = 2;
const NOT_A_COLOR: &str = "Use a color like #2F6FEB.";
const NOT_A_NAME: &str = "Enter a program name, not a path or a pattern.";
const EMPTY_NAME: &str = "Enter a program name.";
const DUPLICATE: &str = "That app is already in the list.";

type Change = Box<dyn FnOnce(&mut AlwaysOnTop)>;

pub(super) fn wire(window: &MainWindow, app: &Rc<App>) {
    let state = window.global::<AlwaysOnTopState>();
    // one model each for the life of the window, so that a focused button survives a redraw
    state.set_pinned(ModelRc::new(VecModel::<PinnedItem>::default()));
    state.set_excluded(ModelRc::new(VecModel::<SharedString>::default()));
    let weak = Rc::downgrade(app);
    let edit = move |change: Change| {
        if let Some(app) = weak.upgrade() {
            app.change(move |controller| {
                controller.cancel_recording();
                controller.edit(|settings| change(&mut settings.always_on_top));
            });
        }
    };
    wire_border(window, edit.clone());
    let set = edit.clone();
    state.on_set_play_sound(move |on| {
        set(Box::new(move |settings| settings.play_sound = on));
    });
    wire_excluded(window, app, edit);
    wire_pinned(window, app);
}

fn wire_border(window: &MainWindow, edit: impl Fn(Change) + Clone + 'static) {
    let state = window.global::<AlwaysOnTopState>();
    let set = edit.clone();
    state.on_set_show_border(move |on| {
        set(Box::new(move |settings| settings.show_border = on));
    });
    let set = edit.clone();
    state.on_set_thickness(move |value| {
        set(Box::new(move |settings| {
            settings.border_thickness = thickness(value);
        }));
    });
    let set = edit.clone();
    let weak = window.as_weak();
    state.on_choose_color(move |choice| {
        // "Custom" keeps the color and only shows the field
        if let Some(window) = weak.upgrade() {
            let state = window.global::<AlwaysOnTopState>();
            state.set_custom_chosen(choice == CUSTOM);
            state.set_color_error(SharedString::new());
        }
        let color = match choice {
            0 => Some(BorderColor::Tool),
            1 => Some(BorderColor::Accent),
            _ => None,
        };
        set(Box::new(move |settings| {
            if let Some(color) = color {
                settings.border_color = color;
            }
        }));
    });
    let set = edit.clone();
    let weak = window.as_weak();
    state.on_set_custom_color(move |text| {
        if let Some(window) = weak.upgrade() {
            window
                .global::<AlwaysOnTopState>()
                .set_color_error(SharedString::new());
        }
        if let Some(color) = custom_color(&text) {
            set(Box::new(move |settings| settings.border_color = color));
        }
    });
    let weak = window.as_weak();
    state.on_accept_custom_color(move |text| {
        // leaving an untouched field is no mistake
        if let Some(window) = weak.upgrade()
            && !text.is_empty()
            && custom_color(&text).is_none()
        {
            window
                .global::<AlwaysOnTopState>()
                .set_color_error(NOT_A_COLOR.into());
        }
    });
}

fn wire_excluded(window: &MainWindow, app: &Rc<App>, edit: impl Fn(Change) + Clone + 'static) {
    let state = window.global::<AlwaysOnTopState>();
    let weak = window.as_weak();
    state.on_edit_excluded(move || {
        if let Some(window) = weak.upgrade() {
            window
                .global::<AlwaysOnTopState>()
                .set_excluded_error(SharedString::new());
        }
    });
    let weak = window.as_weak();
    let set = edit.clone();
    let settings = Rc::downgrade(app);
    state.on_add_excluded(move |text| {
        let (Some(window), Some(app)) = (weak.upgrade(), settings.upgrade()) else {
            return;
        };
        let Ok(controller) = app.controller.try_borrow() else {
            return;
        };
        let added = excluded_name(&text, &controller.settings().always_on_top.excluded_apps);
        drop(controller);
        let state = window.global::<AlwaysOnTopState>();
        match added {
            Ok(name) => {
                state.set_draft(SharedString::new());
                state.set_excluded_error(SharedString::new());
                set(Box::new(move |settings| settings.excluded_apps.push(name)));
            }
            Err(message) => state.set_excluded_error(message.into()),
        }
    });
    let weak = window.as_weak();
    state.on_remove_excluded(move |index| {
        // by name: the list may have changed since it was drawn
        let Some(name) = weak.upgrade().and_then(|window| {
            let at = usize::try_from(index).ok()?;
            window
                .global::<AlwaysOnTopState>()
                .get_excluded()
                .row_data(at)
        }) else {
            return;
        };
        edit(Box::new(move |settings| {
            settings.excluded_apps.retain(|app| *app != name.as_str());
        }));
    });
}

/// By the window of the row that is shown: the list may have changed since it was drawn.
fn wire_unpin(window: &MainWindow, unpin: impl Fn(isize) + 'static) {
    let weak = window.as_weak();
    window.global::<AlwaysOnTopState>().on_unpin(move |index| {
        let row = weak.upgrade().and_then(|window| {
            let at = usize::try_from(index).ok()?;
            window
                .global::<AlwaysOnTopState>()
                .get_pinned()
                .row_data(at)
        });
        if let Some(id) = row.and_then(|row| row.id.parse().ok()) {
            unpin(id);
        }
    });
}

fn wire_pinned(window: &MainWindow, app: &Rc<App>) {
    let state = window.global::<AlwaysOnTopState>();
    let pins = app.shared.always_on_top.clone();
    wire_unpin(window, move |id| pins.unpin(id));
    let pins = app.shared.always_on_top.clone();
    state.on_unpin_all(move || pins.unpin_all());
}

pub(super) fn refresh(window: &MainWindow, settings: &Settings, pins: &always_on_top::Shared) {
    let state = window.global::<AlwaysOnTopState>();
    let settings = &settings.always_on_top;
    state.set_show_border(settings.show_border);
    state.set_thickness(settings.border_thickness.into());
    state.set_play_sound(settings.play_sound);
    // a color that changes without a tab click, as on "Reset all", ends "Custom"
    let stored = SharedString::from(settings.border_color.to_string());
    if stored != state.get_stored_color() {
        state.set_stored_color(stored);
        if !matches!(settings.border_color, BorderColor::Rgb { .. }) {
            state.set_custom_chosen(false);
            state.set_color_error(SharedString::new());
        }
    }
    let (color, custom) = color_choice(settings.border_color, state.get_custom_chosen());
    state.set_color(color);
    state.set_custom_color(custom.into());
    let items = pins.list().into_iter().map(|pinned| PinnedItem {
        id: pinned.window.to_string().into(),
        app: pinned.app.into(),
        title: pinned.title.into(),
    });
    update(&state.get_pinned(), items.collect());
    let excluded = settings.excluded_apps.iter().map(SharedString::from);
    update(&state.get_excluded(), excluded.collect());
}

/// Changes only the rows that differ.
fn update<T: Clone + PartialEq + 'static>(model: &ModelRc<T>, rows: Vec<T>) {
    let Some(model) = model.as_any().downcast_ref::<VecModel<T>>() else {
        return;
    };
    let count = rows.len();
    for (at, row) in rows.into_iter().enumerate() {
        match model.row_data(at) {
            Some(old) if old == row => {}
            Some(_) => model.set_row_data(at, row),
            None => model.push(row),
        }
    }
    while model.row_count() > count {
        model.remove(model.row_count() - 1);
    }
}

/// The selected tab and what the custom field shows.
fn color_choice(color: BorderColor, custom_chosen: bool) -> (i32, String) {
    match color {
        BorderColor::Rgb { .. } => (CUSTOM, color.to_string()),
        _ if custom_chosen => (CUSTOM, String::new()),
        BorderColor::Tool => (0, String::new()),
        BorderColor::Accent => (1, String::new()),
    }
}

fn custom_color(text: &str) -> Option<BorderColor> {
    text.trim()
        .parse()
        .ok()
        .filter(|color| matches!(color, BorderColor::Rgb { .. }))
}

/// The name to add: `.exe` is appended when missing.
fn excluded_name(text: &str, listed: &[String]) -> Result<String, &'static str> {
    let text = text.trim();
    if text.is_empty() || text.eq_ignore_ascii_case(".exe") {
        return Err(EMPTY_NAME);
    }
    // what no file name can hold, and the extension alone
    if text.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
        return Err(NOT_A_NAME);
    }
    let mut name = text.to_owned();
    if !name.to_lowercase().ends_with(".exe") {
        name.push_str(".exe");
    }
    let lower = name.to_lowercase();
    if listed.iter().any(|other| other.to_lowercase() == lower) {
        return Err(DUPLICATE);
    }
    Ok(name)
}

fn thickness(value: i32) -> u8 {
    let range = AlwaysOnTop::BORDER_THICKNESS;
    u8::try_from(value.clamp((*range.start()).into(), (*range.end()).into()))
        .unwrap_or(*range.start())
}

#[cfg(test)]
mod tests;
