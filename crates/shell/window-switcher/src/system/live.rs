//! [`System`] on the real desktop.

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::thread;
use std::time::Instant;

use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::platform::windows::WindowExtWindows;
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::{ComponentHandle, PhysicalPosition};
use tt_core::Modifiers;
use tt_core::switcher::{RectF, Snapshot, fit_preview};
use tt_ui::pictures;
use tt_win::focus::Target;
use tt_win::window_style::{Rect, cursor_position, monitor_at, move_window, set_tool_window};
use tt_win::windows_list::{self, WindowState};
use tt_win::{input, thumbnail};

use super::{Deliver, IconJob, IconSet, IconSizes, Loaded, Ready, Screen, SizedIcon, System};
use crate::ui::{SwitcherWindow, Tokens};

/// Where the window waits until it is cloaked.
const OFF_SCREEN: i32 = -20_000;

pub(crate) struct Live;

fn native_handle(window: &slint::Window) -> Option<isize> {
    window
        .with_winit_window(
            |native| match native.window_handle().map(|handle| handle.as_raw()) {
                Ok(RawWindowHandle::Win32(handle)) => Some(handle.hwnd.get()),
                _ => None,
            },
        )
        .flatten()
}

/// The backdrop behind the window where it can have one; otherwise it stays opaque.
fn frost(ui: &SwitcherWindow, window: isize, apply: impl FnOnce(isize, bool) -> bool) {
    let tokens = ui.global::<Tokens<'_>>();
    tokens.set_glass(apply(window, tokens.get_dark()));
}

/// The setup that needs the native window.
fn dress(ui: &SwitcherWindow, window: isize, at: Rect) {
    // without cloaking it stays off screen until it is painted
    match thumbnail::set_cloaked(window, true) {
        Ok(()) => place(window, at),
        Err(error) => tracing::warn!(%error, "switcher not cloaked"),
    }
    ui.window()
        .with_winit_window(|native| native.set_skip_taskbar(true));
    if let Err(error) = set_tool_window(window) {
        tracing::warn!(%error, "switcher not styled");
    }
    if let Err(error) = thumbnail::round_corners(window) {
        tracing::debug!(%error, "switcher corners not rounded");
    }
    // while it is still cloaked
    frost(ui, window, tt_win::backdrop::apply);
    tt_win::backdrop::keep_material(window);
    // emoji for the search field arrive as two halves
    let typer = tt_ui::char_typer(ui);
    if let Err(error) = tt_win::text_input::join_surrogates(window, typer) {
        tracing::warn!(%error, "emoji may not be typed into the switcher");
    }
}

fn place(window: isize, at: Rect) {
    // twice: arriving on a monitor with another scale changes the size
    for _ in 0..2 {
        if let Err(error) = move_window(window, at) {
            tracing::warn!(%error, "switcher not placed");
        }
    }
}

fn sized_variant(native: &tt_win::process::Icon, size: u32) -> SizedIcon {
    let icon = if native.width == size && native.height == size {
        native.clone()
    } else if let Some(rgba) =
        tt_core::resample::resize_rgba(&native.rgba, (native.width, native.height), (size, size))
    {
        tt_win::process::Icon {
            width: size,
            height: size,
            rgba,
        }
    } else {
        native.clone()
    };
    let shadow = pictures::contact_shadow(&icon.rgba, icon.width, icon.height);
    SizedIcon { icon, shadow }
}

fn work(icons: Vec<IconJob>, sizes: IconSizes, deliver: &Deliver) {
    match windows_list::read() {
        Ok(snapshot) => deliver(Loaded::Facts(Box::new(snapshot))),
        Err(error) => tracing::warn!(%error, "window facts not read"),
    }
    for job in icons {
        let app_id = job.app_id.as_deref();
        if let Some(native) = windows_list::icon_native(job.window, app_id, job.exe.as_deref()) {
            deliver(Loaded::Icon(Box::new(IconSet {
                identity: job.identity,
                row: sized_variant(&native, sizes.row),
                caption: sized_variant(&native, sizes.caption),
                preview: sized_variant(&native, sizes.preview),
            })));
        }
    }
}

impl System for Live {
    fn read(&self) -> Option<Snapshot> {
        windows_list::read_fast()
            .inspect_err(|error| tracing::warn!(%error, "windows not listed"))
            .ok()
    }

    fn load(&self, icons: Vec<IconJob>, sizes: IconSizes, deliver: Deliver) {
        let worker = thread::Builder::new().name("tt-switcher-load".into());
        let spawned = worker.spawn(move || {
            if catch_unwind(AssertUnwindSafe(|| work(icons, sizes, &deliver))).is_err() {
                tracing::error!("switcher worker failed");
            }
        });
        if let Err(error) = spawned {
            tracing::warn!(%error, "switcher worker not started");
        }
    }

    fn screen(&self) -> Option<Screen> {
        let monitor = cursor_position().and_then(monitor_at);
        let monitor = monitor
            .inspect_err(|error| tracing::warn!(%error, "no monitor for the switcher"))
            .ok()?;
        Some(Screen {
            work: monitor.work,
            scale: monitor.dpi as f32 / 96.0,
        })
    }

    fn show(
        &self,
        ui: &SwitcherWindow,
        at: Rect,
        ready: Ready,
    ) -> Result<(), slint::PlatformError> {
        ui.window()
            .set_position(PhysicalPosition::new(OFF_SCREEN, OFF_SCREEN));
        ui.show()?;
        let ui = ui.clone_strong();
        // a zero timer is not enough: timers may run before the event loop makes windows
        slint::spawn_local(async move {
            let made = ui.window().winit_window().await;
            let window = made.ok().and_then(|_| native_handle(ui.window()));
            if let Some(window) = window {
                dress(&ui, window, at);
            }
            ready(window);
        })
        .map(drop)
        .map_err(|error| slint::PlatformError::Other(error.to_string()))
    }

    fn reveal(&self, window: isize, at: Rect) {
        place(window, at);
        if let Err(error) = thumbnail::set_cloaked(window, false) {
            tracing::debug!(%error, "switcher not uncloaked");
        }
        // a click without a move must still land where the pointer is
        if let Err(error) = thumbnail::announce_pointer(window) {
            tracing::debug!(%error, "pointer not announced to the switcher");
        }
    }

    fn set_alpha(&self, window: isize, alpha: u8) {
        if let Err(error) = thumbnail::set_alpha(window, alpha) {
            tracing::debug!(%error, "switcher not faded");
        }
    }

    fn activate(&self, window: isize) -> bool {
        // not winit's `focus_window`: it injects an Alt press that can stay down
        // the Start menu and other flyouts are dismissed first
        tt_win::flyout::take(window, &mut Target::foreground())
    }

    fn state(&self, window: isize, pid: u32) -> WindowState {
        windows_list::state(window, pid)
    }

    fn is_elevated(&self, window: isize) -> bool {
        Target::from_window(window).is_some_and(|target| target.is_above_us())
    }

    fn is_foreground(&self, window: isize) -> bool {
        Target::foreground().is_some_and(|front| front.id() == window)
    }

    fn held(&self) -> Modifiers {
        let down = input::held_modifiers();
        [
            (down.ctrl, Modifiers::CTRL),
            (down.alt, Modifiers::ALT),
            (down.shift, Modifiers::SHIFT),
            (down.win, Modifiers::WIN),
        ]
        .into_iter()
        .filter(|&(on, _)| on)
        .fold(Modifiers::NONE, |all, (_, one)| all | one)
    }

    fn right_alt_down(&self) -> bool {
        input::right_alt_down()
    }

    fn now(&self) -> Instant {
        Instant::now()
    }

    fn animations(&self) -> bool {
        tt_win::shell_items::animations_enabled()
    }

    fn preview(&self, on: isize, source: isize, area: RectF, scale: f32) -> Option<Box<dyn Any>> {
        let thumbnail = thumbnail::Thumbnail::register(on, source)
            .and_then(|thumbnail| {
                let size = thumbnail.source_size()?;
                Ok(fit_preview(area, scale, size).map(|at| (thumbnail, at)))
            })
            .and_then(|fitted| {
                fitted
                    .map(|(thumbnail, at)| thumbnail.show(at).map(|()| thumbnail))
                    .transpose()
            });
        match thumbnail {
            Ok(shown) => shown.map(|thumbnail| Box::new(thumbnail) as Box<dyn Any>),
            Err(error) => {
                tracing::debug!(%error, "no preview");
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_glass_it_is_given_and_drops_it_again() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = SwitcherWindow::new().expect("window");
        let tokens = ui.global::<Tokens<'_>>();
        tokens.set_dark(true);
        frost(&ui, 7, |window, dark| window == 7 && dark);
        assert!(tokens.get_glass());
        frost(&ui, 7, |_, _| false);
        assert!(!tokens.get_glass());
    }
}
