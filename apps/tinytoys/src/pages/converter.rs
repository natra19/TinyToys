//! Data and callbacks of the groups in `ui/pages/converter.slint`, and the data notices of the
//! About page.

use std::rc::Rc;

use slint::ComponentHandle;
use tt_core::Settings;
use tt_core::settings::Converter;

use crate::app::App;
use crate::ui::{ConverterState, MainWindow};

const BAD_HOURS: &str = "The start must be before the end.";

pub(super) fn wire(window: &MainWindow, app: &Rc<App>) {
    notices(window);
    let state = window.global::<ConverterState>();
    let shared = app.shared.converter.clone();
    state.on_open(move || shared.open());
    let weak = Rc::downgrade(app);
    wire_hours(window, move |start, end| {
        if let Some(app) = weak.upgrade() {
            app.change(move |controller| {
                controller.cancel_recording();
                controller.edit(|settings| {
                    settings.converter.work_start = start;
                    settings.converter.work_end = end;
                });
            });
        }
    });
}

/// The versions of the data the tool ships with; they never change while the app runs.
pub(crate) fn notices(window: &MainWindow) {
    let state = window.global::<ConverterState>();
    let version = converter::tzdb_version();
    state.set_zone_data(format!("IANA tzdata {version}, updated with the app.").into());
    let date = converter::data_date();
    state.set_city_names(format!("{} Data of {date}.", converter::ATTRIBUTION).into());
}

/// A choice that would not leave the start before the end is refused: nothing is saved, so the
/// list keeps the old hour, and the page says why.
fn wire_hours(window: &MainWindow, save: impl Fn(u8, u8) + Clone + 'static) {
    let state = window.global::<ConverterState>();
    let choose = move |window: &MainWindow, at: i32, is_start: bool| {
        let state = window.global::<ConverterState>();
        // the lists begin at 00:00 and at 01:00
        let start = if is_start { at } else { state.get_work_start() };
        let end = 1 + if is_start { state.get_work_end() } else { at };
        match hours(start, end) {
            Some((start, end)) => {
                state.set_hours_error("".into());
                save(start, end);
            }
            None => state.set_hours_error(BAD_HOURS.into()),
        }
    };
    let weak = window.as_weak();
    let pick = choose.clone();
    state.on_choose_work_start(move |at| {
        if let Some(window) = weak.upgrade() {
            pick(&window, at, true);
        }
    });
    let weak = window.as_weak();
    state.on_choose_work_end(move |at| {
        if let Some(window) = weak.upgrade() {
            choose(&window, at, false);
        }
    });
}

fn hours(start: i32, end: i32) -> Option<(u8, u8)> {
    let start = u8::try_from(start).ok()?;
    let end = u8::try_from(end).ok()?;
    (Converter::WORK_START.contains(&start) && Converter::WORK_END.contains(&end) && start < end)
        .then_some((start, end))
}

pub(crate) fn refresh(window: &MainWindow, settings: &Settings) {
    let state = window.global::<ConverterState>();
    state.set_work_start(settings.converter.work_start.into());
    state.set_work_end(i32::from(settings.converter.work_end) - 1);
}

#[cfg(test)]
mod tests;
