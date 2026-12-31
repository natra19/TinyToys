//! Connects the Units tab's callbacks to its state.

use slint::ComponentHandle;

use super::super::Run;
use super::Units;
use crate::ui::{ConverterWindow, UnitsData};

pub(in crate::window) fn wire(ui: &ConverterWindow, run: &Run) {
    let data = ui.global::<UnitsData<'_>>();
    let edit = |work: fn(&mut Units, &ConverterWindow)| {
        let run = run.clone();
        move || run.run(|w| work(&mut w.units.borrow_mut(), &w.ui))
    };
    let typed = edit(Units::input_edited);
    data.on_query_edited(move |_| typed());
    data.on_input_focused(edit(Units::input_focused));
    let to = edit(Units::result_edited);
    data.on_to_edited(move |_| to());
    data.on_swap(edit(Units::swap));
    let r = run.clone();
    data.on_category_requested(move |index| {
        r.run(|w| w.units.borrow_mut().set_category(&w.ui, index));
    });
    let r = run.clone();
    data.on_from_unit_requested(move |index| {
        r.run(|w| w.units.borrow_mut().set_from_unit(&w.ui, index));
    });
    let r = run.clone();
    data.on_to_unit_requested(move |index| {
        r.run(|w| w.units.borrow_mut().set_to_unit(&w.ui, index));
    });
    let r = run.clone();
    data.on_use_alternative(move |index| {
        r.run(|w| {
            w.units.borrow_mut().use_alternative(&w.ui, index);
            // the button that was pressed is gone
            w.focus_input();
        });
    });
    let r = run.clone();
    data.on_copy(move |with_unit| {
        r.run(|w| {
            let text = w.units.borrow().result_text(with_unit);
            if let Some(text) = text {
                w.copy(text);
            }
        });
    });
    let r = run.clone();
    data.on_copy_common(move |index| {
        r.run(|w| {
            let text = w.units.borrow().common_text(index);
            if let Some(text) = text {
                w.copy(text);
            }
        });
    });
}
