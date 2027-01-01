//! Between the flow's values and the properties and control ids of the windows.

use super::Send;
use crate::annotate::{Controls, TextBox, action, bar_state};
use crate::flow::{Input, Key, Mode};
use crate::overlay::Event;
use crate::record::Choices;
use crate::toolbar::Strip;
use crate::ui::{
    AnnotatePopupWindow, AnnotateWindow, RecordSetupWindow, SelectionWindow, StripWindow,
    TextWindow,
};

pub(super) fn act(send: &Send) -> impl Fn(slint::SharedString) + 'static + use<> {
    let send = send.clone();
    move |id| {
        if let Some(action) = action(&id) {
            send(Event::Input(Input::Do(action)));
        }
    }
}

pub(super) fn keys(send: &Send) -> impl Fn(slint::SharedString, bool, bool) + 'static + use<> {
    let send = send.clone();
    move |text, shift, control| {
        if let Some(key) = Key::from_text(&text) {
            send(Event::Input(Input::Key {
                key,
                shift,
                control,
            }));
        }
    }
}

pub(in crate::module) fn set_strip(window: &StripWindow, strip: &Strip) {
    window.set_show_scrolling(crate::SCROLLING_CAPTURE);
    window.set_window_mode(strip.mode == Mode::Window);
    window.set_screen_mode(strip.mode == Mode::Screen);
    window.set_scroll_mode(crate::SCROLLING_CAPTURE && strip.mode == Mode::Scrolling);
    window.set_record_mode(strip.mode == Mode::Record);
    window.set_has_last(strip.has_last);
    window.set_show_settings(strip.show_settings);
}

pub(in crate::module) fn set_selection(window: &SelectionWindow, record_allowed: bool) {
    window.set_show_scrolling(crate::SCROLLING_CAPTURE);
    window.set_record_enabled(record_allowed);
    window.set_record_tip(
        if record_allowed {
            "Record this area  R"
        } else {
            "Record one screen at a time"
        }
        .into(),
    );
}

pub(in crate::module) fn set_setup(window: &RecordSetupWindow, choices: Choices, video: bool) {
    let gif = choices.gif();
    window.set_gif(gif);
    window.set_can_record(gif || video);
    window.set_system_sound(choices.system && !gif);
    window.set_microphone(choices.microphone && !gif);
    window.set_clicks(choices.clicks);
    window.set_countdown(match choices.countdown {
        0 => "No countdown".into(),
        seconds => slint::format!("{seconds} s countdown"),
    });
    window.set_hint(crate::record::text::setup_hint(choices, video).into());
}

pub(in crate::module) fn set_annotate(window: &AnnotateWindow, controls: &Controls) {
    window.set_bar(bar_state(controls));
}

pub(in crate::module) fn set_popup(window: &AnnotatePopupWindow, controls: &Controls) {
    window.set_bar(bar_state(controls));
}

/// A premultiplied Slint image of an opaque-or-not picture.
pub(crate) fn image(picture: &tt_core::capture::Picture) -> slint::Image {
    let mut buffer =
        slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(picture.width(), picture.height());
    for (to, from) in buffer
        .make_mut_slice()
        .iter_mut()
        .zip(picture.bgra().as_chunks::<4>().0)
    {
        *to = slint::Rgba8Pixel {
            r: from[2],
            g: from[1],
            b: from[0],
            a: from[3],
        };
    }
    slint::Image::from_rgba8(buffer)
}

pub(in crate::module) fn set_text_box(window: &TextWindow, text: &TextBox) {
    window.set_backdrop(image(&text.background));
    window.set_px(text.px as i32);
    // The side room of the GDI text, so that the committed text does not jump.
    window.set_side((text.px / 8) as i32);
    let [r, g, b] = text.colour;
    window.set_ink(slint::Color::from_rgb_u8(r, g, b));
    window.set_initial(text.initial.as_str().into());
}
