//! Data and callbacks of the groups in `ui/pages/advanced-copy.slint`.

use std::rc::Rc;

use slint::ComponentHandle;
use tt_core::Settings;
use tt_core::settings::AdvancedCopy;

use crate::app::App;
use crate::ui::{AdvancedCopyState, MainWindow};

/// The separators with a name, in the order of the list; any other is "Custom".
const SEPARATORS: [&str; 3] = ["\r\n", "\r\n\r\n", " "];
const CUSTOM: usize = SEPARATORS.len();

pub(super) fn wire(window: &MainWindow, app: &Rc<App>) {
    let state = window.global::<AdvancedCopyState>();
    let weak = Rc::downgrade(app);
    let edit = move |change: Box<dyn FnOnce(&mut AdvancedCopy)>| {
        if let Some(app) = weak.upgrade() {
            app.change(move |controller| {
                controller.cancel_recording();
                controller.edit(|settings| change(&mut settings.advanced_copy));
            });
        }
    };
    let set = edit.clone();
    state.on_set_restore(move |on| {
        set(Box::new(move |settings| settings.restore_clipboard = on));
    });
    let set = edit.clone();
    state.on_set_restore_delay(move |value| {
        set(Box::new(move |settings| {
            settings.restore_delay_ms = milliseconds(value);
        }));
    });
    let set = edit.clone();
    state.on_set_copy_timeout(move |value| {
        set(Box::new(move |settings| {
            settings.copy_timeout_ms = milliseconds(value);
        }));
    });
    let set = edit.clone();
    let weak_window = window.as_weak();
    state.on_choose_separator(move |choice| {
        let choice = usize::try_from(choice).unwrap_or_default();
        // "Custom" keeps the separator and only shows the field
        if let Some(window) = weak_window.upgrade() {
            window
                .global::<AdvancedCopyState>()
                .set_custom_chosen(choice >= CUSTOM);
        }
        let separator = SEPARATORS.get(choice);
        set(Box::new(move |settings| {
            if let Some(separator) = separator {
                settings.append_separator = (*separator).to_owned();
            }
        }));
    });
    state.on_set_custom_separator(move |text| {
        edit(Box::new(move |settings| {
            settings.append_separator = text.into();
        }));
    });
    let handle = app.shared.advanced_copy.clone();
    state.on_clear_collection(move || handle.clear_collection());
}

pub(super) fn refresh(window: &MainWindow, settings: &Settings, handle: &advanced_copy::Handle) {
    let state = window.global::<AdvancedCopyState>();
    let settings = &settings.advanced_copy;
    state.set_restore(settings.restore_clipboard);
    state.set_restore_delay(i32::try_from(settings.restore_delay_ms).unwrap_or_default());
    state.set_copy_timeout(i32::try_from(settings.copy_timeout_ms).unwrap_or_default());
    let choice = choice_of(&settings.append_separator, state.get_custom_chosen());
    state.set_separator(i32::try_from(choice).unwrap_or_default());
    state.set_custom_separator(typed(&settings.append_separator).into());
    state.set_collected(i32::try_from(handle.collected()).unwrap_or_default());
}

/// What the field shows: a single-line field cannot show a line break, and typing next to one
/// would keep it unseen.
fn typed(separator: &str) -> &str {
    if separator.contains(['\r', '\n']) {
        ""
    } else {
        separator
    }
}

fn choice_of(separator: &str, custom_chosen: bool) -> usize {
    SEPARATORS
        .iter()
        .position(|named| *named == separator)
        .filter(|_| !custom_chosen)
        .unwrap_or(CUSTOM)
}

fn milliseconds(value: i32) -> u32 {
    let range = AdvancedCopy::MILLISECONDS;
    u32::try_from(value)
        .unwrap_or_default()
        .clamp(*range.start(), *range.end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_separator_without_a_name_is_custom() {
        assert_eq!(choice_of("\r\n", false), 0);
        assert_eq!(choice_of(" ", false), 2);
        assert_eq!(choice_of("; ", false), CUSTOM);
        assert_eq!(choice_of(" ", true), CUSTOM);
    }

    #[test]
    fn a_line_break_is_not_put_into_the_field() {
        assert_eq!(typed("\r\n"), "");
        assert_eq!(typed("; "), "; ");
    }

    #[test]
    fn times_stay_in_the_allowed_range() {
        assert_eq!(milliseconds(-1), 100);
        assert_eq!(milliseconds(700), 700);
        assert_eq!(milliseconds(9999), 5000);
    }
}
