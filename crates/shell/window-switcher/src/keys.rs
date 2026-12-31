//! What a key event of the switcher's window means. Releases are taken from real key events
//! only ("Hold mode"); in search mode plain typing goes on to the text field, so that input
//! methods work.

use slint::winit_030::winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};
use tt_core::switcher::{Arrow, Event};
use tt_core::{Hotkey, Modifiers};

#[cfg(test)]
mod tests;

/// The parts of a winit key event that matter.
#[derive(Clone, Debug)]
pub(crate) struct Stroke {
    pub(crate) pressed: bool,
    pub(crate) repeat: bool,
    /// Made by winit on focus gain or loss, not by a key.
    pub(crate) synthetic: bool,
    /// The key without modifiers.
    pub(crate) key: Key,
    pub(crate) physical: PhysicalKey,
}

/// What is known besides the event itself.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Context {
    pub(crate) searching: bool,
    pub(crate) composing: bool,
    pub(crate) held: Modifiers,
    pub(crate) right_alt: bool,
    /// The registered hotkey.
    pub(crate) chord: Hotkey,
}

#[derive(Default)]
pub(crate) struct Meaning {
    pub(crate) event: Option<Event>,
    /// The window's controls do not get the key.
    pub(crate) consumed: bool,
}

fn used(event: Event) -> Meaning {
    Meaning {
        event: Some(event),
        consumed: true,
    }
}

const SWALLOWED: Meaning = Meaning {
    event: None,
    consumed: true,
};
const PASSED_ON: Meaning = Meaning {
    event: None,
    consumed: false,
};

pub(crate) fn interpret(stroke: &Stroke, context: Context) -> Meaning {
    if stroke.synthetic {
        return SWALLOWED;
    }
    if !stroke.pressed {
        return released(stroke, context);
    }
    if let Some(meaning) = special(stroke, context) {
        return meaning;
    }
    command(stroke, context).unwrap_or_else(|| text(stroke, context))
}

fn released(stroke: &Stroke, context: Context) -> Meaning {
    let modifier = match stroke.key {
        Key::Named(NamedKey::Alt | NamedKey::AltGraph) => Modifiers::ALT,
        Key::Named(NamedKey::Super) => Modifiers::WIN,
        Key::Named(NamedKey::Control) => Modifiers::CTRL,
        _ => return PASSED_ON,
    };
    if !context.chord.modifiers().contains(modifier) {
        return PASSED_ON;
    }
    Meaning {
        event: Some(Event::ModifierReleased {
            still_held: context.held,
            synthetic: false,
        }),
        consumed: false,
    }
}

/// Alt is down, and it is not the AltGr that types characters.
fn alt(context: Context) -> bool {
    let altgr = context.right_alt && context.held.contains(Modifiers::CTRL);
    context.held.contains(Modifiers::ALT) && !altgr
}

fn digit(physical: PhysicalKey) -> Option<u8> {
    let PhysicalKey::Code(code) = physical else {
        return None;
    };
    [
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
        KeyCode::Digit9,
    ]
    .iter()
    .zip(1..)
    .find_map(|(&one, number)| (one == code).then_some(number))
}

fn is_chord_key(stroke: &Stroke, chord: Hotkey) -> bool {
    let name = chord.key().name();
    if name == "`" {
        return stroke.physical == PhysicalKey::Code(KeyCode::Backquote);
    }
    match &stroke.key {
        Key::Character(text) => text.eq_ignore_ascii_case(name),
        Key::Named(named) => format!("{named:?}").eq_ignore_ascii_case(name),
        _ => false,
    }
}

/// Keys told apart by where they are: left Ctrl, the digits and the chord key.
fn special(stroke: &Stroke, context: Context) -> Option<Meaning> {
    let chord = context.chord.modifiers();
    let holding = !context.searching;
    if stroke.physical == PhysicalKey::Code(KeyCode::ControlLeft) {
        if !holding || stroke.repeat || chord.contains(Modifiers::CTRL) {
            return Some(PASSED_ON);
        }
        return Some(used(Event::LeftCtrlPressed {
            altgr: context.right_alt,
        }));
    }
    if let Some(digit) = digit(stroke.physical)
        && (holding || alt(context))
    {
        return Some(used(Event::Digit {
            digit,
            alt: alt(context),
        }));
    }
    // It only arrives when the Shift variant is not registered.
    if context.held.contains(chord) && is_chord_key(stroke, context.chord) {
        let back = context.held.contains(Modifiers::SHIFT);
        return Some(Meaning {
            event: back.then_some(Event::Hotkey(tt_core::switcher::Open::Backward)),
            consumed: true,
        });
    }
    None
}

fn command(stroke: &Stroke, context: Context) -> Option<Meaning> {
    let Key::Named(named) = stroke.key else {
        return None;
    };
    Some(match named {
        NamedKey::Escape => used(Event::Escape),
        NamedKey::Enter => used(Event::Enter {
            composing: context.composing,
        }),
        NamedKey::ArrowLeft => used(Event::Arrow(Arrow::Left)),
        NamedKey::ArrowRight => used(Event::Arrow(Arrow::Right)),
        NamedKey::ArrowUp => used(Event::Arrow(Arrow::Up)),
        NamedKey::ArrowDown => used(Event::Arrow(Arrow::Down)),
        NamedKey::Tab if context.searching => used(Event::Tab {
            back: context.held.contains(Modifiers::SHIFT),
        }),
        NamedKey::Tab => SWALLOWED,
        _ => return None,
    })
}

/// Letters, space and Backspace.
fn text(stroke: &Stroke, context: Context) -> Meaning {
    if !context.searching {
        return match &stroke.key {
            Key::Character(text) if text.chars().all(char::is_alphabetic) => {
                used(Event::Letter(text.to_string()))
            }
            _ => SWALLOWED,
        };
    }
    // without Alt the text field gets the key, and input methods work
    if !alt(context) {
        return PASSED_ON;
    }
    match &stroke.key {
        Key::Character(text) => used(Event::Letter(text.to_string())),
        Key::Named(NamedKey::Space) => used(Event::Letter(" ".into())),
        Key::Named(NamedKey::Backspace) => used(Event::Backspace),
        _ => SWALLOWED,
    }
}
