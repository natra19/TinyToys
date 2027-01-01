//! What a finished capture can be besides a file and a clipboard entry: a pinned picture, or
//! something to read.

use std::rc::Rc;
use std::sync::Arc;

use tt_core::capture::Rect;
use tt_core::capture::document::Document;

use super::{Held, Inner, Shared, Wanted, jobs};
use crate::ocr::{Hooks, Screen};
use crate::pin::{Pin, PinEvent, Refused, Slot, Spot};
use crate::shot::Shot;

const PINNED: &str = "Pinned to the screen";
const NOT_PINNED: &str = "Couldn\u{2019}t pin the picture.";

/// Where a pin was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    Overlay,
    Card,
    Preview,
}

/// A pinned picture and its own outputs.
pub(super) struct Pinned {
    pub(super) id: u64,
    pub(super) pin: Pin,
    /// The flattened picture, for Copy and Save.
    pub(super) held: Shared,
}

impl Inner {
    /// Pins the picture of `held` as it is now. What came of it is said by [`Inner::pinned`];
    /// only a refusal by the limits is returned.
    pub(super) fn pin(self: &Rc<Self>, held: &Shared, from: Asked) -> Result<(), Refused> {
        let shot = held.borrow().shot.clone();
        let (width, height) = shot.document.output_size();
        let slot = self.budget.reserve(u64::from(width) * u64::from(height))?;
        let origin = match from {
            Asked::Preview => None,
            Asked::Overlay | Asked::Card => shot.at.map(|rect| rect.origin),
        };
        let spot = Spot {
            work: shot.place.work,
            dpi: shot.place.dpi,
            origin,
        };
        // nothing drawn: the pixels are shared
        if !jobs::changed(&shot) {
            let shown = self.show_pin(shot, slot, spot);
            self.pinned(held, from, shown);
            return Ok(());
        }
        // flattened off the UI thread: a hidden area is never in a pinned picture
        let weak = Rc::downgrade(self);
        let held = Rc::clone(held);
        self.workers.borrow_mut().run(
            move || {
                let flat = jobs::flattened(&shot).map(|picture| Arc::new(picture.into_owned()));
                (shot, flat)
            },
            move |(shot, flat)| {
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                let shown = match flat {
                    Ok(base) => inner.show_pin(Shot { base, ..shot }, slot, spot),
                    Err(_) => {
                        tracing::warn!("no memory to pin a picture");
                        false
                    }
                };
                inner.pinned(&held, from, shown);
            },
        );
        Ok(())
    }

    /// The pin is on screen, or it could not be made: said where it was asked for.
    pub(super) fn pinned(self: &Rc<Self>, held: &Shared, from: Asked, shown: bool) {
        if from == Asked::Preview
            && let Some((preview, open)) = self.preview.borrow().as_ref()
            && Rc::ptr_eq(open, held)
        {
            let text = if shown { PINNED } else { NOT_PINNED };
            preview.set_status(text, !shown);
        }
        if !shown && held.borrow().original.is_some() {
            // no card is up for an opened file
            self.library_toast(NOT_PINNED);
        } else if !shown {
            held.borrow_mut().notice = Some(NOT_PINNED);
            self.show_card(held);
        } else if from == Asked::Card {
            drop(self.card.take());
        }
    }

    /// `shot.base` is what is shown: its drawings are already part of it, or it has none.
    fn show_pin(self: &Rc<Self>, shot: Shot, slot: Slot, spot: Spot) -> bool {
        let picture = Arc::clone(&shot.base);
        let scale = shot.document.scale();
        let Some(document) = Document::new(picture.width(), picture.height(), scale) else {
            return false;
        };
        let held = Shot {
            document,
            warnings: Default::default(),
            marks: Vec::new(),
            saved: None,
            at: None,
            ..shot
        };
        let id = self.next_pin.replace(self.next_pin.get() + 1);
        let weak = Rc::downgrade(self);
        let appearance = *self.appearance.borrow();
        let made = Pin::new(picture, slot, spot, &appearance, move |event| {
            if let Some(inner) = weak.upgrade() {
                inner.pin_event(id, event);
            }
        });
        match made {
            Ok(pin) => {
                self.pins.borrow_mut().push(Pinned {
                    id,
                    pin,
                    held: Rc::new(std::cell::RefCell::new(Held::new(held))),
                });
                true
            }
            Err(error) => {
                tracing::error!(%error, "a picture could not be pinned");
                false
            }
        }
    }

    pub(super) fn pin_event(self: &Rc<Self>, id: u64, event: PinEvent) {
        let held = {
            let pins = self.pins.borrow();
            let found = pins.iter().find(|pinned| pinned.id == id);
            found.map(|pinned| Rc::clone(&pinned.held))
        };
        let Some(held) = held else {
            return;
        };
        match event {
            PinEvent::Copy => self.start(
                &held,
                Wanted {
                    copy: true,
                    save: jobs::SaveTo::Nowhere,
                    card: false,
                },
            ),
            PinEvent::Save => self.save(&held),
            PinEvent::Close => {
                let closed = {
                    let mut pins = self.pins.borrow_mut();
                    let at = pins.iter().position(|pinned| pinned.id == id);
                    at.map(|at| pins.remove(at))
                };
                drop(closed);
            }
        }
    }

    /// What an output of a pinned picture came to, on the pin.
    pub(super) fn tell_pin(&self, held: &Shared, text: &str, error: bool) {
        let pins = self.pins.borrow();
        if let Some(pinned) = pins.iter().find(|p| Rc::ptr_eq(&p.held, held)) {
            pinned.pin.set_status(text, error);
        }
    }

    /// The card's `Pin`: the card goes when the picture is pinned, else it says why not.
    pub(super) fn pin_from_card(self: &Rc<Self>, held: &Shared) {
        if let Err(refused) = self.pin(held, Asked::Card) {
            held.borrow_mut().notice = Some(refused.text());
            self.show_card(held);
        }
    }

    pub(super) fn pin_from_preview(self: &Rc<Self>, held: &Shared) {
        if let Err(refused) = self.pin(held, Asked::Preview)
            && let Some((preview, _)) = self.preview.borrow().as_ref()
        {
            preview.set_status(refused.text(), true);
        }
    }

    /// Opens the reading panel on the picture of `held`.
    pub(super) fn read_held(&self, held: &Shared, at: Option<Rect>) {
        let mut shot = held.borrow().shot.clone();
        shot.marks = Vec::new();
        self.reading.read(shot, at);
    }
}

impl super::After {
    pub(crate) fn set_hooks(&self, hooks: Hooks) {
        self.0.reading.set_hooks(hooks);
    }

    /// The settings page's `Download`: the offer, with its words, in the panel.
    pub(crate) fn download_engine(&self) {
        self.0.reading.offer(here());
    }

    pub(crate) fn remove_engine(&self) -> Result<(), &'static str> {
        self.0.reading.remove()
    }

    /// Shows the licences of the engine and of what it contains.
    pub(crate) fn show_licences(&self) {
        let shown = self.0.reading.notices().map(|file| {
            // tests open no window
            if !cfg!(test)
                && let Err(error) = tt_win::shell::reveal_in_explorer(&file)
            {
                tracing::warn!(%error, "the licences were not shown");
            }
        });
        if let Err(error) = shown {
            tracing::warn!(kind = ?error.kind(), "the notices were not written");
        }
    }

    #[cfg(test)]
    pub(crate) fn pins(&self) -> Vec<(u64, slint::Weak<crate::ui::PinWindow>)> {
        use slint::ComponentHandle;
        let pins = self.0.pins.borrow();
        pins.iter()
            .map(|p| (p.id, p.pin.window().as_weak()))
            .collect()
    }
}

/// The monitor under the pointer.
pub(super) fn here() -> Screen {
    let monitor =
        tt_win::window_style::cursor_position().and_then(tt_win::window_style::monitor_at);
    match monitor {
        Ok(monitor) if !cfg!(test) => {
            let work = monitor.work;
            Screen {
                work: Rect::from_edges(
                    i64::from(work.x),
                    i64::from(work.y),
                    i64::from(work.x) + i64::from(work.width),
                    i64::from(work.y) + i64::from(work.height),
                ),
                dpi: monitor.dpi,
                at: None,
            }
        }
        _ => Screen {
            work: Rect::default(),
            dpi: 96,
            at: None,
        },
    }
}

/// Appearance for the pins and the panel.
pub(super) fn theme(inner: &Inner, appearance: tt_core::Appearance) {
    for pinned in inner.pins.borrow().iter() {
        pinned.pin.set_theme(&appearance);
    }
    inner.reading.set_appearance(appearance);
}
