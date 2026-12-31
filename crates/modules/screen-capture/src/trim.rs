//! The trim window of an MP4 recording. [`Trimmer`] decides; this binds it to the window.

pub(crate) mod model;
pub(crate) mod player;
pub(crate) mod saver;
#[cfg(test)]
pub(crate) mod tests;
pub(crate) mod trimmer;

use std::rc::Rc;
use std::time::Duration;

use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::window::Theme as TitleTheme;
use slint::{CloseRequestResponse, ComponentHandle, ModelRc, PhysicalPosition, Timer, VecModel};
use tt_core::Appearance;
use tt_ui::{apply_theme, release_modifiers};
use tt_win::focus::Target;
use tt_win::record::read::Picture;

use self::model::clock;
use self::player::THUMBS;
use self::trimmer::{Phase, TrimCommand, TrimFace, Trimmer};
use crate::shot::Place;
use crate::ui::{Tokens, TrimWindow};

/// The window's logical size, and that of its picture.
pub(crate) const SIZE: (f32, f32) = (760.0, 598.0);
/// Room kept for the title bar and the frame, logical.
const TITLE: f32 = 40.0;
/// Below this the picture is too small to be of use.
const LOWEST: f32 = 360.0;
const PICTURE: (f32, f32) = (736.0, 390.0);

pub(crate) fn image(picture: &Picture) -> slint::Image {
    let mut buffer =
        slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(picture.width, picture.height);
    for (to, from) in buffer
        .make_mut_slice()
        .iter_mut()
        .zip(picture.rgba.as_chunks::<4>().0)
    {
        *to = slint::Rgba8Pixel::new(from[0], from[1], from[2], from[3]);
    }
    slint::Image::from_rgba8_premultiplied(buffer)
}

/// The largest picture the preview shows on a monitor, in pixels.
pub(crate) fn most(dpi: u32) -> (u32, u32) {
    let scale = dpi as f32 / 96.0;
    (
        (PICTURE.0 * scale).round() as u32,
        (PICTURE.1 * scale).round() as u32,
    )
}

/// The window's logical height on a monitor: less than [`SIZE`] when the work area is low,
/// and then the picture is what shrinks.
pub(crate) fn height(place: Place) -> f32 {
    let scale = place.dpi.max(1) as f32 / 96.0;
    (place.work.height as f32 / scale - TITLE)
        .floor()
        .clamp(LOWEST, SIZE.1)
}

pub(crate) fn set_face(window: &TrimWindow, face: &TrimFace, start: Duration, end: Duration) {
    window.set_state(
        match face.phase {
            Phase::Loading => "loading",
            Phase::Broken => "broken",
            Phase::Ready => "ready",
            Phase::Playing => "playing",
            Phase::Saving => "saving",
            Phase::Asking => "asking",
        }
        .into(),
    );
    window.set_start(face.start);
    window.set_end(face.end);
    window.set_at(face.at);
    window.set_time(face.time.as_str().into());
    window.set_length(face.length.as_str().into());
    window.set_range(face.range.as_str().into());
    window.set_note(face.note.as_str().into());
    window.set_error(face.error.into());
    window.set_progress(face.progress);
    window.set_reminded(face.reminded);
    window.set_start_text(clock(start).into());
    window.set_end_text(clock(end).into());
}

fn command(id: &str) -> Option<TrimCommand> {
    Some(match id {
        "play" => TrimCommand::PlayPause,
        "mark-start" => TrimCommand::MarkStart,
        "mark-end" => TrimCommand::MarkEnd,
        "back" => TrimCommand::Step(-1),
        "forward" => TrimCommand::Step(1),
        "release" => TrimCommand::Release,
        "save" => TrimCommand::Save,
        "cancel-save" => TrimCommand::CancelSave,
        "keep" => TrimCommand::KeepSaving,
        "stop" => TrimCommand::StopAndClose,
        "escape" => TrimCommand::Escape,
        "close" => TrimCommand::Close,
        _ => return None,
    })
}

/// The window on screen. Dropping it closes the preview and stops a save.
pub(crate) struct TrimView {
    window: TrimWindow,
    thumbs: Rc<VecModel<slint::Image>>,
    /// Which thumbnails are already on screen.
    shown: [bool; THUMBS],
    picture_time: Option<Duration>,
    asking: bool,
}

impl TrimView {
    /// Callbacks go to `send`, later, never from inside a callback of the window.
    pub(crate) fn new(
        appearance: &Appearance,
        send: impl Fn(TrimCommand) + 'static,
    ) -> Result<Self, slint::PlatformError> {
        let window = TrimWindow::new()?;
        apply_theme!(&window, appearance);
        let thumbs = Rc::new(VecModel::from(vec![slint::Image::default(); THUMBS]));
        window.set_thumbs(ModelRc::from(thumbs.clone()));
        let send = Rc::new(send);
        let later = move |command: TrimCommand| {
            let send = send.clone();
            Timer::single_shot(Duration::ZERO, move || send(command));
        };
        let act = later.clone();
        window.on_act(move |id| {
            if let Some(command) = command(&id) {
                act(command);
            }
        });
        let press = later.clone();
        window.on_press(move |x, width| press(TrimCommand::Press(x, width)));
        let drag = later.clone();
        window.on_drag(move |x, width| drag(TrimCommand::Drag(x, width)));
        window.window().on_close_requested(move || {
            later(TrimCommand::Close);
            CloseRequestResponse::KeepWindowShown
        });
        Ok(Self {
            window,
            thumbs,
            shown: [false; THUMBS],
            picture_time: None,
            asking: false,
        })
    }

    /// In the middle of the work area, with the keyboard.
    pub(crate) fn show(&self, appearance: &Appearance, place: Place) {
        let scale = place.dpi as f32 / 96.0;
        let tall = height(place);
        self.window.set_tall(tall);
        let middle = |start: i64, length: u32, logical: f32| {
            (start + (i64::from(length) - (logical * scale).round() as i64).max(0) / 2) as i32
        };
        self.window.window().set_position(PhysicalPosition::new(
            middle(place.work.left(), place.work.width, SIZE.0),
            middle(place.work.top(), place.work.height, tall + TITLE),
        ));
        if let Err(error) = self.window.show() {
            tracing::warn!(%error, "the trim window was not shown");
            return;
        }
        self.window.invoke_grab_focus();
        let dark = appearance.dark;
        crate::native::when_made(&self.window, move |window, handle| {
            tt_win::dpi_drag::keep_steady_when_dragged(handle);
            let title = if dark {
                TitleTheme::Dark
            } else {
                TitleTheme::Light
            };
            window
                .window()
                .with_winit_window(|native| native.set_theme(Some(title)));
            activate(handle);
        });
    }

    pub(crate) fn focus(&self) {
        self.window.window().set_minimized(false);
        if let Some(handle) = crate::native::handle(self.window.window()) {
            activate(handle);
        }
        self.window.invoke_grab_focus();
    }

    pub(crate) fn set_theme(&self, appearance: &Appearance) {
        apply_theme!(&self.window, appearance);
    }

    /// Shows what the trimmer holds.
    pub(crate) fn update(&mut self, trimmer: &Trimmer) {
        let face = trimmer.face();
        let cut = trimmer.cut();
        let (start, end) = cut.map_or_else(Default::default, |c| (c.start, c.end));
        set_face(&self.window, &face, start, end);
        if let Some(picture) = trimmer.picture()
            && self.picture_time != Some(picture.time)
        {
            self.picture_time = Some(picture.time);
            self.window.set_picture(image(picture));
        }
        for index in 0..THUMBS {
            if !self.shown[index]
                && let Some(thumb) = trimmer.thumb(index)
            {
                self.shown[index] = true;
                slint::Model::set_row_data(self.thumbs.as_ref(), index, image(thumb));
            }
        }
        let asking = face.phase == Phase::Asking;
        if asking != self.asking {
            self.asking = asking;
            if asking {
                self.window.invoke_focus_keep();
            } else {
                self.window.invoke_grab_focus();
            }
        }
    }
}

impl Drop for TrimView {
    fn drop(&mut self) {
        release_modifiers(self.window.window());
        if let Err(error) = self.window.hide() {
            tracing::warn!(%error, "the trim window was not hidden");
        }
    }
}

fn activate(handle: isize) {
    // not winit's `focus_window`: it injects an Alt press that can stay down
    if !Target::from_window(handle).is_some_and(|target| target.activate()) {
        tracing::debug!("the trim window did not get the keyboard");
    }
}
