//! The Color details window: the swatch and every format, each with Copy.

use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::platform::windows::WindowExtWindows;
use slint::winit_030::winit::window::Theme as TitleTheme;
use slint::{CloseRequestResponse, ComponentHandle, PhysicalPosition, Timer};
use tt_core::color::format;
use tt_core::settings::ColorFormat;
use tt_core::{Appearance, Rgb};
use tt_ui::{ToolWindow, apply_theme, create_tool_window, release_modifiers};
use tt_win::focus::Target;
use tt_win::window_style::{Point, cursor_position, monitor_at, set_tool_window, set_topmost};

use crate::native;
use crate::ui::{DetailsWindow, Tokens};

/// The order of the rows and of `copy(index)`.
pub(crate) const FORMATS: [ColorFormat; 4] = [
    ColorFormat::Hex,
    ColorFormat::Rgb,
    ColorFormat::Hsl,
    ColorFormat::Oklch,
];

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Command {
    Copy(String),
    OpenSettings,
    Close,
}

/// Colour codes must not reach a log, not even through `{:?}`.
impl fmt::Debug for Command {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Copy(_) => "Copy",
            Self::OpenSettings => "OpenSettings",
            Self::Close => "Close",
        })
    }
}

pub(crate) struct Details {
    window: DetailsWindow,
    /// Where the keyboard was before the window opened.
    previous: Option<Target>,
}

impl Details {
    /// A hidden window showing `color`. `command` is called later, never from inside the
    /// window's own callback.
    pub(crate) fn new(
        color: Rgb,
        appearance: &Appearance,
        command: impl Fn(Command) + 'static,
    ) -> Result<Self, slint::PlatformError> {
        let window = create_tool_window(ToolWindow::Active, DetailsWindow::new)?;
        apply_theme!(&window, appearance);
        window.set_swatch(slint::Color::from_rgb_u8(color.0, color.1, color.2));
        let [hex, rgb, hsl, oklch] = FORMATS.map(|kind| format(color, kind));
        window.set_hex(hex.into());
        window.set_rgb(rgb.into());
        window.set_hsl(hsl.into());
        window.set_oklch(oklch.into());
        wire(&window, color, Rc::new(command));
        Ok(Self {
            window,
            previous: None,
        })
    }

    #[cfg(test)]
    pub(crate) fn window(&self) -> &DetailsWindow {
        &self.window
    }

    pub(crate) fn set_theme(&self, appearance: &Appearance) {
        apply_theme!(&self.window, appearance);
        let title = if appearance.dark {
            TitleTheme::Dark
        } else {
            TitleTheme::Light
        };
        self.window
            .window()
            .with_winit_window(|native| native.set_theme(Some(title)));
    }

    /// Shows the window beside `near` and gives it the keyboard.
    pub(crate) fn show(
        &mut self,
        near: Option<Point>,
        appearance: &Appearance,
    ) -> Result<(), slint::PlatformError> {
        self.previous = Target::foreground();
        if let Some(at) = near.or_else(|| cursor_position().ok()) {
            place_beside(&self.window, at);
        }
        self.window.show()?;
        self.window.invoke_grab_focus();
        let appearance = *appearance;
        native::when_made(&self.window, move |window, handle| {
            style(handle);
            let dark = appearance.dark;
            window.window().with_winit_window(|native| {
                native.set_skip_taskbar(true);
                native.set_theme(Some(if dark {
                    TitleTheme::Dark
                } else {
                    TitleTheme::Light
                }));
            });
            // not winit's `focus_window`: it injects an Alt press that can stay down
            if !Target::from_window(handle).is_some_and(|target| target.activate()) {
                tracing::warn!("Color details did not get the keyboard");
            }
        });
        Ok(())
    }
}

/// No taskbar button, and above other windows until it is closed: it is there to copy
/// several codes, one after the other. A new pick closes it first.
fn style(handle: isize) {
    tt_win::dpi_drag::keep_steady_when_dragged(handle);
    if let Err(error) = set_tool_window(handle) {
        tracing::warn!(%error, "Color details not styled");
    }
    if let Err(error) = set_topmost(handle, true) {
        tracing::warn!(%error, "Color details not kept on top");
    }
}

/// Gives the keyboard back when this window still has it.
impl Drop for Details {
    fn drop(&mut self) {
        let had_keyboard = native::handle(self.window.window())
            .and_then(Target::from_window)
            .is_some_and(|window| window.is_foreground());
        release_modifiers(self.window.window());
        if let Err(error) = self.window.hide() {
            tracing::warn!(%error, "Color details not hidden");
        }
        if had_keyboard && let Some(previous) = &self.previous {
            previous.activate();
        }
    }
}

fn place_beside(window: &DetailsWindow, cursor: Point) {
    let Ok(monitor) = monitor_at(cursor) else {
        return;
    };
    let tokens = window.global::<Tokens<'_>>();
    let scale = monitor.dpi as f32 / 96.0;
    let px = |logical: f32| (logical * scale).round() as i32;
    let area = monitor.work;
    let (x, y) = tt_core::color::loupe::place(
        (cursor.x, cursor.y),
        // the title bar is part of the window
        (
            px(tokens.get_details_width()),
            px(tokens.get_details_height() + tokens.get_row_height()),
        ),
        px(tokens.get_loupe_gap()),
        (area.x, area.y, area.width, area.height),
    );
    window.window().set_position(PhysicalPosition::new(x, y));
}

fn wire(window: &DetailsWindow, color: Rgb, command: Rc<dyn Fn(Command)>) {
    let later = move |what: Command| {
        let command = command.clone();
        Timer::single_shot(Duration::ZERO, move || command(what));
    };
    let run = later.clone();
    window.on_copy(move |index| {
        if let Some(&kind) = usize::try_from(index).ok().and_then(|at| FORMATS.get(at)) {
            run(Command::Copy(format(color, kind)));
        }
    });
    let run = later.clone();
    window.on_open_settings(move || run(Command::OpenSettings));
    let run = later.clone();
    window.on_dismiss(move || run(Command::Close));
    window.window().on_close_requested(move || {
        later(Command::Close);
        // hidden when it is dropped, while it still has the keyboard to give back
        CloseRequestResponse::KeepWindowShown
    });
}

#[cfg(test)]
mod tests;
