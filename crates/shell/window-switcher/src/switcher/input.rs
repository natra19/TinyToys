//! What the window reports: keys, focus, the mouse and the worker's results.

use std::rc::Rc;

use slint::winit_030::winit::event::{ElementState, Ime, WindowEvent};
use slint::winit_030::winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{CloseRequestResponse, ComponentHandle};
use tt_core::switcher::{Event, Mode};

use super::{Inner, Opening};
use crate::keys::{Context, Stroke, interpret};
use crate::ui::SwitcherData;

impl Inner {
    pub(super) fn wire(self: &Rc<Self>, opening: &Rc<Opening>) {
        let data = opening.ui.global::<SwitcherData<'_>>();
        let edited = self.later(opening, |inner, opening| {
            let query = opening.ui.global::<SwitcherData<'_>>().get_query();
            inner.feed(opening, Event::QueryChanged(query.into()));
        });
        data.on_query_edited(move |_| edited());
        data.on_search_clicked(self.later(opening, |inner, opening| {
            inner.feed(opening, Event::SearchClicked);
        }));
        data.on_loaded(self.later(opening, |inner, opening| inner.loaded(opening)));
        let (inner, weak) = (Rc::downgrade(self), Rc::downgrade(opening));
        data.on_item_clicked(move |index| {
            if let (Some(inner), Some(opening)) = (inner.upgrade(), weak.upgrade()) {
                inner.guard(|inner| inner.clicked(&opening, index));
            }
        });
        let lost = self.later(opening, |inner, opening| {
            inner.feed(opening, Event::FocusLost);
        });
        opening.ui.window().on_close_requested(move || {
            lost();
            CloseRequestResponse::KeepWindowShown
        });
        let (inner, weak) = (Rc::downgrade(self), Rc::downgrade(opening));
        opening.ui.window().on_winit_window_event(move |_, event| {
            let mut result = EventResult::Propagate;
            if let (Some(inner), Some(opening)) = (inner.upgrade(), weak.upgrade()) {
                inner.guard(|inner| result = inner.window_event(&opening, event));
            }
            result
        });
    }

    fn window_event(self: &Rc<Self>, opening: &Rc<Opening>, event: &WindowEvent) -> EventResult {
        match event {
            WindowEvent::Focused(true) => self.focused(opening),
            WindowEvent::Focused(false) => self.unfocused(opening),
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => {
                let stroke = Stroke {
                    pressed: event.state == ElementState::Pressed,
                    repeat: event.repeat,
                    synthetic: *is_synthetic,
                    key: event.key_without_modifiers(),
                    physical: event.physical_key,
                };
                if self.key(opening, &stroke) {
                    return EventResult::PreventDefault;
                }
            }
            WindowEvent::Ime(Ime::Preedit(text, _)) => opening.composing.set(!text.is_empty()),
            WindowEvent::Ime(Ime::Commit(_) | Ime::Disabled) => opening.composing.set(false),
            // the thumbnail's physical rectangle is wrong now
            WindowEvent::ScaleFactorChanged { .. } => {
                opening.preview.borrow_mut().release();
                let again = self.later(opening, |inner, opening| inner.render(opening));
                slint::Timer::single_shot(std::time::Duration::ZERO, again);
            }
            _ => {}
        }
        EventResult::Propagate
    }

    pub(crate) fn focused(self: &Rc<Self>, opening: &Rc<Opening>) {
        let event = Event::FocusGained {
            held: self.system.held(),
            now: self.system.now(),
        };
        self.feed(opening, event);
    }

    pub(crate) fn unfocused(self: &Rc<Self>, opening: &Rc<Opening>) {
        // taking the focus back after a failed switch leaves a late report behind
        let ours = opening
            .handle
            .get()
            .is_some_and(|handle| self.system.is_foreground(handle));
        if !ours {
            self.feed(opening, Event::FocusLost);
        }
    }

    /// True when the key was used up.
    pub(crate) fn key(self: &Rc<Self>, opening: &Rc<Opening>, stroke: &Stroke) -> bool {
        let context = Context {
            searching: opening.session.borrow().mode() == Mode::Search,
            composing: opening.composing.get(),
            held: self.system.held(),
            right_alt: self.system.right_alt_down(),
            chord: opening.chord,
        };
        let meaning = interpret(stroke, context);
        if let Some(event) = meaning.event {
            self.feed(opening, event);
        }
        meaning.consumed
    }
}
