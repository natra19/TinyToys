//! The window of a GIF being made, bottom right where its card will be, and the folder dialog.

use std::time::Duration;

use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{CloseRequestResponse, ComponentHandle, Timer};
use tt_core::Appearance;
use tt_ui::{ToolWindow, apply_theme, create_tool_window, release_modifiers};
use tt_win::file_dialog::{self, Dialog};
use tt_win::focus::Target;

use super::{MakingCommand, MakingFace, MakingMessage, MakingState, MakingView};
use crate::card::{CARD_WIDTH, physical_size};
use crate::record::card::corner;
use crate::record::session::{Message, Post};
use crate::record::text;
use crate::shot::Place;
use crate::ui::{MakingWindow, Tokens};

pub(crate) fn set_face(window: &MakingWindow, face: &MakingFace) {
    window.set_state(
        match face.state {
            MakingState::Making => "making",
            MakingState::Asking | MakingState::AskingFailed => "ask",
            MakingState::Failed => "failed",
        }
        .into(),
    );
    window.set_progress(face.progress);
    window.set_reason(face.reason.into());
    window.set_kept(text::GIF_KEPT.into());
}

fn command(id: &str) -> Option<MakingCommand> {
    Some(match id {
        "cancel" => MakingCommand::Cancel,
        "keep" => MakingCommand::Keep,
        "discard" => MakingCommand::Discard,
        "retry" => MakingCommand::Retry,
        "folder" => MakingCommand::ChooseFolder,
        _ => return None,
    })
}

/// The cards of the same corner go above this window.
fn take_room(window: &MakingWindow, place: Place) {
    let gap = (8 * place.dpi + 48) / 96;
    let target = physical_size((CARD_WIDTH, window.get_wanted_height().max(1.0)), place.dpi);
    let height = target.1.max(window.window().size().height);
    crate::stack::set(height + gap);
}

fn place_making(window: &MakingWindow, place: Place) {
    corner(
        window.window(),
        (CARD_WIDTH, window.get_wanted_height().max(1.0)),
        place,
        0,
    );
    take_room(window, place);
}

pub(crate) struct MakingWindows {
    theme: Appearance,
    post: Post,
    window: Option<MakingWindow>,
    asking: bool,
    dialog: Option<Dialog>,
}

impl MakingWindows {
    pub(crate) fn new(theme: Appearance, post: Post) -> Self {
        Self {
            theme,
            post,
            window: None,
            asking: false,
            dialog: None,
        }
    }

    fn make(&self, place: Place) -> Option<MakingWindow> {
        let window = create_tool_window(ToolWindow::Inactive, MakingWindow::new)
            .map_err(|error| tracing::warn!(%error, "no window for the GIF"))
            .ok()?;
        apply_theme!(&window, &self.theme);
        let post = self.post.clone();
        window.on_act(move |id| {
            if let Some(command) = command(&id) {
                let post = post.clone();
                // Queued, so that the window is not closed from inside its own callback.
                Timer::single_shot(Duration::ZERO, move || {
                    post(Message::Making(MakingMessage::Command(command)));
                });
            }
        });
        let weak = window.as_weak();
        window.on_pressed_card(move || {
            let Some(window) = weak.upgrade() else {
                return;
            };
            // not winit's `focus_window`: it injects an Alt press that can stay down
            let target = crate::native::handle(window.window()).and_then(Target::from_window);
            if target.is_some_and(|target| target.activate()) {
                window.invoke_grab_focus();
            }
        });
        let weak = window.as_weak();
        window.window().on_close_requested(move || {
            if let Some(window) = weak.upgrade() {
                window.invoke_act("cancel".into());
            }
            CloseRequestResponse::KeepWindowShown
        });
        let weak = window.as_weak();
        window.window().on_winit_window_event(move |_, event| {
            if matches!(
                event,
                WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Resized(_)
            ) {
                let weak = weak.clone();
                Timer::single_shot(Duration::ZERO, move || {
                    if let Some(window) = weak.upgrade() {
                        place_making(&window, place);
                    }
                });
            }
            EventResult::Propagate
        });
        Some(window)
    }
}

impl MakingView for MakingWindows {
    fn show(&mut self, face: &MakingFace, place: Place) {
        let made = self.window.is_none();
        if made {
            self.window = self.make(place);
        }
        let Some(window) = &self.window else {
            return;
        };
        set_face(window, face);
        if made {
            place_making(window, place);
            if let Err(error) = window.show() {
                tracing::warn!(%error, "the GIF window was not shown");
                return;
            }
            crate::native::when_made(window, move |window, handle| {
                use tt_win::window_style::{set_no_activate, set_tool_window, set_topmost};
                let styled = set_no_activate(handle)
                    .and_then(|()| set_tool_window(handle))
                    .and_then(|()| set_topmost(handle, true));
                if let Err(error) = styled {
                    tracing::debug!(%error, "the GIF window keeps its defaults");
                }
                place_making(window, place);
            });
        } else {
            // its height changes with what it says, after the next layout
            let weak = window.as_weak();
            Timer::single_shot(Duration::ZERO, move || {
                if let Some(window) = weak.upgrade() {
                    place_making(&window, place);
                }
            });
        }
        let asking = face.state == MakingState::Asking || face.state == MakingState::AskingFailed;
        if asking && !self.asking {
            if let Some(target) =
                crate::native::handle(window.window()).and_then(Target::from_window)
            {
                target.activate();
            }
            window.invoke_focus_keep();
        }
        self.asking = asking;
    }

    fn choose_folder(&mut self) {
        let owner = self
            .window
            .as_ref()
            .and_then(|window| crate::native::handle(window.window()));
        let post = self.post.clone();
        let dialog = file_dialog::open_folder(owner.unwrap_or(0), move |answer| {
            let folder = answer.unwrap_or_else(|error| {
                tracing::warn!(%error, "the folder dialog failed");
                None
            });
            post(Message::Making(MakingMessage::Folder(folder)));
        });
        match dialog {
            Ok(dialog) => self.dialog = Some(dialog),
            Err(error) => tracing::warn!(%error, "no folder dialog"),
        }
    }
}

impl Drop for MakingWindows {
    fn drop(&mut self) {
        if let Some(dialog) = self.dialog.take() {
            dialog.close();
        }
        if let Some(window) = self.window.take() {
            release_modifiers(window.window());
            if let Err(error) = window.hide() {
                tracing::warn!(%error, "the GIF window was not hidden");
            }
            crate::stack::set(0);
        }
    }
}
