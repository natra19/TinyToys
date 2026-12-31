//! What each event does in each state.

use std::time::Instant;

use crate::hotkey::Modifiers;

use super::{Arrow, Effect, Event, FOCUS_BOUND, FOCUS_RETRY, Mode, Open, PAINT_DELAY, Session};
use super::{SwitchFailure, text};

impl Session {
    pub fn on(&mut self, event: Event) -> Vec<Effect> {
        let mut effects = Vec::new();
        match (self.mode, event) {
            (Mode::Closed, _) => {}
            (Mode::Switching(_), Event::Switched) => self.close(&mut effects),
            (Mode::Switching(id), Event::SwitchFailed(failure)) => {
                self.switch_failed(id, failure, &mut effects);
            }
            // Activating the target takes our focus: nothing else counts meanwhile.
            (Mode::Switching(_), _) => {}
            (_, Event::FocusGained { held, now }) => {
                self.focus_gained(held, now, &mut effects);
            }
            (_, Event::FocusMissing { now }) => self.focus_missing(now, &mut effects),
            (_, Event::Escape) => self.cancel(&mut effects),
            (_, Event::Clicked(id)) => {
                if self.list.window(id).is_some() {
                    self.switch_to(id, &mut effects);
                }
            }
            (_, Event::Hotkey(open)) => self.hotkey(open, &mut effects),
            (Mode::Pending, Event::PaintDelayElapsed) => {}
            (Mode::Held, Event::PaintDelayElapsed) => self.paint(&mut effects),
            // Not focused yet: keys and focus loss cannot be meant for us.
            (Mode::Pending, _) => {}
            (Mode::Held, event) => self.held(event, &mut effects),
            (Mode::Search, event) => self.search(event, &mut effects),
        }
        effects
    }

    fn focus_gained(&mut self, held: Modifiers, now: Instant, effects: &mut Vec<Effect>) {
        let first = !self.focused;
        self.focused = true;
        self.reclaiming = false;
        if !first || self.mode != Mode::Pending {
            return;
        }
        if !self.any_required(held) {
            self.release(effects);
            return;
        }
        self.mode = Mode::Held;
        if !self.painted {
            // What is left of the delay, counted from the key press.
            let wait = PAINT_DELAY.saturating_sub(now.saturating_duration_since(self.pressed_at));
            effects.push(Effect::StartPaintTimer(wait));
        }
    }

    fn focus_missing(&mut self, now: Instant, effects: &mut Vec<Effect>) {
        // One try after a failed switch: a window without the keyboard must not stay.
        if self.reclaiming {
            self.close(effects);
            return;
        }
        if self.focused {
            return;
        }
        if now.saturating_duration_since(self.pressed_at) < FOCUS_BOUND {
            effects.push(Effect::RetryFocus(FOCUS_RETRY));
        } else {
            effects.push(Effect::CouldNotOpen);
            self.close(effects);
        }
    }

    fn any_required(&self, held: Modifiers) -> bool {
        [Modifiers::CTRL, Modifiers::WIN, Modifiers::ALT]
            .into_iter()
            .any(|m| self.required.contains(m) && held.contains(m))
    }

    /// The modifiers are up in hold mode: switch, or close when there is nothing.
    fn release(&mut self, effects: &mut Vec<Effect>) {
        match self.selected {
            Some(id) => self.switch_to(id, effects),
            None => self.cancel(effects),
        }
    }

    fn hotkey(&mut self, open: Open, effects: &mut Vec<Effect>) {
        match (self.mode, open) {
            (Mode::Search, Open::Pinned) => {}
            (_, Open::Pinned) => self.pin(effects),
            (mode, open) => {
                if mode != Mode::Search {
                    self.paint(effects);
                }
                self.step(open == Open::Backward, effects);
            }
        }
    }

    fn step(&mut self, back: bool, effects: &mut Vec<Effect>) {
        let next = self.selected.and_then(|id| self.view().step(id, back));
        self.select(next, effects);
    }

    fn arrow(&mut self, arrow: Arrow, effects: &mut Vec<Effect>) {
        let view = self.view();
        let next = self.selected.and_then(|id| match arrow {
            Arrow::Left | Arrow::Right => view.column_step(id, arrow == Arrow::Left),
            Arrow::Up | Arrow::Down => view.row_step(id, arrow == Arrow::Up),
        });
        self.select(next, effects);
    }

    fn digit(&mut self, digit: u8, effects: &mut Vec<Effect>) {
        if let Some(id) = self.view().digit(digit) {
            self.switch_to(id, effects);
        }
    }

    fn held(&mut self, event: Event, effects: &mut Vec<Effect>) {
        match event {
            Event::Arrow(arrow) => {
                self.paint(effects);
                self.arrow(arrow, effects);
            }
            Event::ModifierReleased {
                still_held,
                synthetic: false,
            } if !self.any_required(still_held) => self.release(effects),
            Event::Digit { digit, .. } => self.digit(digit, effects),
            Event::Letter(text) => {
                self.pin(effects);
                self.set_query(text, effects);
            }
            Event::LeftCtrlPressed { altgr: false } | Event::SearchClicked => self.pin(effects),
            Event::Enter { composing: false } => {
                if let Some(id) = self.selected {
                    self.switch_to(id, effects);
                }
            }
            Event::FocusLost => self.close(effects),
            _ => {}
        }
    }

    fn search(&mut self, event: Event, effects: &mut Vec<Effect>) {
        match event {
            Event::Arrow(arrow) => self.arrow(arrow, effects),
            Event::Tab { back } => self.step(back, effects),
            Event::Digit { digit, alt: true } => self.digit(digit, effects),
            Event::Letter(text) => {
                let query = format!("{}{text}", self.query);
                self.set_query(query, effects);
            }
            Event::Backspace => {
                let mut query = self.query.clone();
                query.pop();
                self.set_query(query, effects);
            }
            Event::QueryChanged(query) => self.set_query(query, effects),
            Event::Enter { composing: false } => {
                if let Some(id) = self.selected {
                    self.switch_to(id, effects);
                }
            }
            Event::FocusLost => self.close(effects),
            _ => {}
        }
    }

    fn switch_failed(&mut self, id: isize, failure: SwitchFailure, effects: &mut Vec<Effect>) {
        let title = self.list.window(id).map(|(_, w)| w.title.clone());
        let message = match failure {
            SwitchFailure::Closed => {
                self.remove(id);
                text::closed_window(title.as_deref().unwrap_or_default())
            }
            SwitchFailure::NotResponding => text::NOT_RESPONDING.to_owned(),
            SwitchFailure::Elevated => text::RUNS_AS_ADMINISTRATOR.to_owned(),
            SwitchFailure::Other => text::SWITCH_FAILED.to_owned(),
        };
        // Our window takes the focus back, so losing it later closes again.
        self.focused = true;
        self.reclaiming = true;
        self.paint(effects);
        self.mode = Mode::Search;
        self.message = Some(message);
        effects.extend([Effect::TakeFocus, Effect::FocusSearch, Effect::Refresh]);
    }

    /// Drops a closed window and selects its neighbour in the shown list.
    fn remove(&mut self, id: isize) {
        let at = self.view().flat().iter().position(|&w| w == id);
        self.list.remove(id);
        let flat = self.view().flat();
        if self.selected == Some(id) || self.selected.is_none() {
            let at = at.unwrap_or(0).min(flat.len().saturating_sub(1));
            self.selected = flat.get(at).copied();
        }
    }
}
