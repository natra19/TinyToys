//! Data and callbacks of the groups in `ui/pages/desk-notes.slint`.

use std::rc::Rc;

use slint::ComponentHandle;
use tt_core::settings::{DeskNotes, NoteColor};
use tt_core::{ModuleId, Settings};

use crate::app::App;
use crate::ui::{DeskNotesState, MainWindow};

/// In the order of the list.
const COLORS: [NoteColor; 6] = [
    NoteColor::Straw,
    NoteColor::Clay,
    NoteColor::Sage,
    NoteColor::Mist,
    NoteColor::Lilac,
    NoteColor::Paper,
];

pub(super) fn wire(window: &MainWindow, app: &Rc<App>) {
    let state = window.global::<DeskNotesState>();
    let weak = Rc::downgrade(app);
    let edit = move |change: Box<dyn FnOnce(&mut DeskNotes)>| {
        if let Some(app) = weak.upgrade() {
            app.change(move |controller| {
                controller.cancel_recording();
                controller.edit(|settings| change(&mut settings.desk_notes));
            });
        }
    };
    let set = edit.clone();
    state.on_choose_color(move |choice| {
        let color = usize::try_from(choice).ok().and_then(|at| COLORS.get(at));
        if let Some(color) = color.copied() {
            set(Box::new(move |settings| settings.default_color = color));
        }
    });
    let set = edit.clone();
    state.on_set_text_size(move |value| {
        set(Box::new(move |settings| {
            settings.default_text_size = text_size(value);
        }));
    });
    state.on_set_trash_days(move |value| {
        edit(Box::new(move |settings| {
            settings.trash_days = trash_days(value);
        }));
    });
    let weak = Rc::downgrade(app);
    state.on_run(move |action| {
        if let Some(app) = weak.upgrade() {
            app.change(move |controller| controller.run_action(ModuleId::DeskNotes, &action));
        }
    });
    let weak = Rc::downgrade(app);
    state.on_open_folder(move || {
        if let Some(app) = weak.upgrade() {
            app.open_notes_folder();
        }
    });
}

pub(super) fn refresh(window: &MainWindow, settings: &Settings) {
    let state = window.global::<DeskNotesState>();
    let settings = &settings.desk_notes;
    let color = COLORS.iter().position(|c| *c == settings.default_color);
    state.set_color(
        color
            .and_then(|at| i32::try_from(at).ok())
            .unwrap_or_default(),
    );
    state.set_text_size(settings.default_text_size.into());
    state.set_trash_days(settings.trash_days.into());
}

fn text_size(value: i32) -> u8 {
    let range = DeskNotes::TEXT_SIZE;
    u8::try_from(value.clamp((*range.start()).into(), (*range.end()).into()))
        .unwrap_or(*range.start())
}

fn trash_days(value: i32) -> u16 {
    let range = DeskNotes::TRASH_DAYS;
    u16::try_from(value.clamp((*range.start()).into(), (*range.end()).into()))
        .unwrap_or(*range.start())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_stay_in_range() {
        assert_eq!((text_size(-1), text_size(99), text_size(18)), (12, 24, 18));
        assert_eq!((trash_days(0), trash_days(9999)), (1, 365));
    }
}
