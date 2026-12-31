//! Connects the callbacks of the tab to its state.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use slint::ComponentHandle;

use super::{State, ZonesHost};
use crate::ui::{ConverterWindow, ZonesData};

#[derive(Clone)]
struct Link {
    state: Weak<RefCell<State>>,
    host: Rc<dyn ZonesHost>,
}

impl Link {
    fn run(&self, work: impl FnOnce(&mut State, &ConverterWindow)) {
        let Some(state) = self.state.upgrade() else {
            return;
        };
        let mut work = Some(work);
        self.host.run(&mut || {
            let mut state = state.borrow_mut();
            if let (Some(ui), Some(work)) = (state.ui.upgrade(), work.take()) {
                work(&mut state, &ui);
            }
        });
    }
}

pub(super) fn wire(ui: &ConverterWindow, state: &Rc<RefCell<State>>, host: &Rc<dyn ZonesHost>) {
    let link = Link {
        state: Rc::downgrade(state),
        host: host.clone(),
    };
    let data = ui.global::<ZonesData<'_>>();
    let l = link.clone();
    data.on_open_dropdown(move |typed| l.run(|s, _| s.open_dropdown(&typed)));
    let l = link.clone();
    data.on_filter(move |query| l.run(|s, _| s.filter(&query)));
    let l = link.clone();
    data.on_accept(move |index| l.run(|s, _| s.accept(index)));
    let l = link.clone();
    data.on_close_dropdown(move |to_button| l.run(|s, _| s.close_dropdown(to_button)));
    let l = link.clone();
    data.on_date_edited(move || l.run(|s, _| s.dirty[0] = true));
    let l = link.clone();
    data.on_time_edited(move || l.run(|s, _| s.dirty[1] = true));
    let l = link.clone();
    data.on_commit(move || l.run(|s, ui| s.commit(ui)));
    let l = link.clone();
    // the whole window losing the keyboard leaves a half-typed value alone
    data.on_left(move || {
        l.run(|s, ui| {
            if s.host.has_keyboard() {
                s.commit(ui);
            }
        });
    });
    let l = link.clone();
    data.on_zone_requested(move |index| l.run(|s, _| s.choose_zone(index)));
    let l = link.clone();
    data.on_now(move || {
        l.run(|s, _| {
            s.move_to(None);
            s.changed();
        });
    });
    let l = link.clone();
    data.on_answer(move |index| l.run(|s, _| s.answer(index)));
    let l = link.clone();
    data.on_command(move |command| l.run(|s, _| s.command(command)));
    let l = link.clone();
    data.on_row_command(move |row, command| {
        l.run(|s, _| {
            let row = usize::try_from(row).unwrap_or(0);
            s.selected = row.min(s.places.list().len() - 1);
            s.command(command);
        });
    });
    let l = link.clone();
    data.on_select(move |row| {
        l.run(|s, _| {
            let row = usize::try_from(row).unwrap_or(0);
            s.selected = row.min(s.places.list().len() - 1);
            s.render();
        });
    });
    let l = link.clone();
    data.on_pick(move |row, column| l.run(|s, _| s.pick(row, column)));
    let l = link;
    data.on_copy(move || l.run(|s, _| s.copy()));
}
