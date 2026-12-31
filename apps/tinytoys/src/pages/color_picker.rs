//! Data and callbacks of the groups in `ui/pages/color-picker.slint`.

use std::rc::Rc;

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use tt_core::Rgb;
use tt_core::color::{format, parse_hex};
use tt_core::settings::{AfterPick, ColorFormat, ColorPicker, Settings};

use crate::app::App;
use crate::ui::{ColorPickerState, MainWindow, RecentColor};

/// The order of the radio buttons.
const FORMATS: [ColorFormat; 4] = [
    ColorFormat::Hex,
    ColorFormat::Rgb,
    ColorFormat::Hsl,
    ColorFormat::Oklch,
];
const AFTER_PICK: [AfterPick; 2] = [AfterPick::Copy, AfterPick::Details];
/// What the samples show before the first pick.
const SAMPLE: Rgb = Rgb(47, 111, 235);

type Change = Box<dyn FnOnce(&mut ColorPicker)>;

pub(super) fn wire(window: &MainWindow, app: &Rc<App>) {
    let state = window.global::<ColorPickerState>();
    // one model for the life of the window, so that a focused color survives a redraw
    state.set_recent(ModelRc::new(VecModel::<RecentColor>::default()));
    let weak = Rc::downgrade(app);
    let edit = move |change: Change| {
        if let Some(app) = weak.upgrade() {
            app.change(move |controller| {
                controller.cancel_recording();
                controller.edit(|settings| change(&mut settings.color_picker));
            });
        }
    };
    wire_settings(window, edit);
    wire_actions(window, app);
}

fn wire_settings(window: &MainWindow, edit: impl Fn(Change) + Clone + 'static) {
    let state = window.global::<ColorPickerState>();
    let set = edit.clone();
    state.on_choose_format(move |choice| {
        if let Some(&chosen) = usize::try_from(choice).ok().and_then(|at| FORMATS.get(at)) {
            set(Box::new(move |settings| settings.format = chosen));
        }
    });
    let set = edit.clone();
    state.on_choose_after_pick(move |choice| {
        if let Some(&chosen) = usize::try_from(choice)
            .ok()
            .and_then(|at| AFTER_PICK.get(at))
        {
            set(Box::new(move |settings| settings.after_pick = chosen));
        }
    });
    state.on_set_history_size(move |value| {
        let size = history_size(value);
        edit(Box::new(move |settings| settings.history_size = size));
    });
}

fn wire_actions(window: &MainWindow, app: &Rc<App>) {
    let state = window.global::<ColorPickerState>();
    let picker = app.shared.color_picker.clone();
    state.on_pick(move || picker.pick());
    let picker = app.shared.color_picker.clone();
    let weak = window.as_weak();
    state.on_copy_recent(move |index| {
        if let Some(color) = weak.upgrade().and_then(|window| row(&window, index)) {
            picker.copy(color);
        }
    });
    let picker = app.shared.color_picker.clone();
    let weak = window.as_weak();
    state.on_remove_recent(move |index| {
        if let Some(color) = weak.upgrade().and_then(|window| row(&window, index)) {
            picker.remove(color);
        }
    });
    let picker = app.shared.color_picker.clone();
    state.on_clear_recent(move || picker.clear());
}

/// The color of the row that is shown: the list may have changed since it was drawn.
fn row(window: &MainWindow, index: i32) -> Option<Rgb> {
    let at = usize::try_from(index).ok()?;
    let row = window
        .global::<ColorPickerState>()
        .get_recent()
        .row_data(at)?;
    parse_hex(&row.hex)
}

fn history_size(value: i32) -> u8 {
    let range = ColorPicker::HISTORY_SIZE;
    u8::try_from(value.clamp((*range.start()).into(), (*range.end()).into()))
        .unwrap_or(*range.start())
}

pub(super) fn refresh(window: &MainWindow, settings: &Settings, picker: &color_picker::Shared) {
    let state = window.global::<ColorPickerState>();
    let settings = &settings.color_picker;
    let recent = picker.recent();
    state.set_format(position(&FORMATS, settings.format));
    state.set_after_pick(position(&AFTER_PICK, settings.after_pick));
    state.set_history_size(settings.history_size.into());
    let sample = recent.first().copied().unwrap_or(SAMPLE);
    let [hex, rgb, hsl, oklch] = FORMATS.map(|kind| SharedString::from(format(sample, kind)));
    state.set_sample_hex(hex);
    state.set_sample_rgb(rgb);
    state.set_sample_hsl(hsl);
    state.set_sample_oklch(oklch);
    update(&state.get_recent(), recent.iter().map(|&color| item(color)));
}

fn position<T: PartialEq>(all: &[T], chosen: T) -> i32 {
    all.iter()
        .position(|one| *one == chosen)
        .and_then(|at| i32::try_from(at).ok())
        .unwrap_or(0)
}

fn item(color: Rgb) -> RecentColor {
    RecentColor {
        hex: format(color, ColorFormat::Hex).into(),
        swatch: slint::Color::from_rgb_u8(color.0, color.1, color.2),
    }
}

/// Changes only the rows that differ.
fn update(model: &ModelRc<RecentColor>, rows: impl Iterator<Item = RecentColor>) {
    let Some(model) = model.as_any().downcast_ref::<VecModel<RecentColor>>() else {
        return;
    };
    let mut count = 0;
    for (at, row) in rows.enumerate() {
        match model.row_data(at) {
            Some(old) if old == row => {}
            Some(_) => model.set_row_data(at, row),
            None => model.push(row),
        }
        count = at + 1;
    }
    while model.row_count() > count {
        model.remove(model.row_count() - 1);
    }
}

#[cfg(test)]
mod tests;
