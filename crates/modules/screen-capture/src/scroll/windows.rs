//! The panel, the four edges of the frame and the size chip, as Slint windows placed in
//! physical pixels and left out of captures.

use std::cell::Cell;
use std::rc::Rc;

use slint::{ComponentHandle, PhysicalPosition, PhysicalSize};
use tt_core::Appearance;
use tt_core::capture::{Picture, Rect};
use tt_ui::{ToolWindow, apply_theme, create_tool_window, release_modifiers};
use tt_win::focus::Target;

use super::face::{Face, PanelMode};
use super::place;
use super::session::{Message, ScrollView};
use super::state::Command;
use crate::flow::{Key, Monitor};
use crate::native::OnScreen;
use crate::ui::{ScrollChipWindow, ScrollEdgeWindow, ScrollPanelWindow, Tips, Tokens};

pub(crate) type Send = Rc<dyn Fn(Message)>;

const HIDDEN: &str = "This Windows version can\u{2019}t keep the panel out of the picture, so it \
                      is hidden. Press the capture shortcut when you are done.";

fn command(id: &str) -> Option<Command> {
    Some(match id {
        "scroll" => Command::Scroll,
        "stop" => Command::Stop,
        "done" => Command::Done,
        "cancel" => Command::Cancel,
        "copy" => Command::Copy,
        "preview" => Command::Preview,
        "save" => Command::Save,
        "again" => Command::Again,
        "keep" => Command::Keep,
        "discard" => Command::Discard,
        _ => return None,
    })
}

fn mode_name(mode: PanelMode) -> &'static str {
    match mode {
        PanelMode::Manual => "manual",
        PanelMode::Auto => "auto",
        PanelMode::Finishing => "finishing",
        PanelMode::Stopped => "stopped",
        PanelMode::Confirm => "confirm",
    }
}

pub(crate) fn set_face(window: &ScrollPanelWindow, face: &Face) {
    window.set_mode(mode_name(face.mode).into());
    window.set_heading(face.title.into());
    window.set_warning(face.warning.into());
    window.set_body(face.text.as_str().into());
    window.set_height_text(face.height.as_str().into());
    window.set_kept_label(face.label.into());
    window.set_can_scroll(face.can_scroll);
}

pub(crate) fn wire(window: &ScrollPanelWindow, send: &Send) {
    let act = Rc::clone(send);
    window.on_act(move |id| {
        if let Some(command) = command(&id) {
            act(Message::Command(command));
        }
    });
    let keys = Rc::clone(send);
    window.on_key(move |text, _, control| {
        if let Some(key) = Key::from_text(&text) {
            keys(Message::Key { key, control });
        }
    });
}

/// The tooltip is drawn inside the panel: it wraps, and it needs no window of its own.
pub(crate) fn tips(window: &ScrollPanelWindow) {
    let tips = window.global::<Tips<'_>>();
    let weak = window.as_weak();
    tips.on_show(move |text, _, _| {
        if let Some(window) = weak.upgrade() {
            window.invoke_show_tip(text);
        }
    });
    let weak = window.as_weak();
    tips.on_hide(move || {
        if let Some(window) = weak.upgrade() {
            window.invoke_hide_tip();
        }
    });
}

/// Moves a window and keeps it out of captures; `hidden` hears when Windows cannot do that.
fn settle<T: ComponentHandle + 'static>(
    component: &T,
    at: Rect,
    after: impl FnOnce(&T, isize, bool) + 'static,
) {
    let window = component.window();
    window.set_position(PhysicalPosition::new(at.origin.x, at.origin.y));
    window.set_size(PhysicalSize::new(at.width, at.height));
    if let Err(error) = component.show() {
        tracing::warn!(%error, "a capture window was not shown");
        return;
    }
    crate::native::when_made(component, move |component, handle| {
        let window = component.window();
        window.set_position(PhysicalPosition::new(at.origin.x, at.origin.y));
        window.set_size(PhysicalSize::new(at.width, at.height));
        let excluded = tt_win::window_style::exclude_from_capture(handle);
        if let Err(error) = tt_win::window_style::set_topmost(handle, true) {
            tracing::debug!(%error, "a capture window keeps its layer");
        }
        after(component, handle, excluded.is_ok());
    });
}

fn move_to(window: &slint::Window, at: Rect) {
    window.set_position(PhysicalPosition::new(at.origin.x, at.origin.y));
    window.set_size(PhysicalSize::new(at.width, at.height));
}

struct Frame {
    edges: [OnScreen<ScrollEdgeWindow>; 4],
    chip: Option<OnScreen<ScrollChipWindow>>,
}

pub(crate) struct Panel {
    theme: Appearance,
    send: Send,
    window: Option<ScrollPanelWindow>,
    frame: Option<Frame>,
    /// Where the keyboard goes back to.
    previous: Option<Target>,
    /// The panel could not be kept out of captures and lies over the region.
    unusable: Rc<Cell<bool>>,
    notice: Rc<dyn Fn(&str)>,
}

/// Physical pixels of a logical size on a monitor.
fn physical(width: f32, height: f32, monitor: Monitor) -> (u32, u32) {
    let scale = monitor.dpi as f32 / 96.0;
    (
        (width * scale).round() as u32,
        (height * scale).round() as u32,
    )
}

impl Panel {
    pub(crate) fn new(theme: Appearance, send: Send, notice: Rc<dyn Fn(&str)>) -> Self {
        Self {
            theme,
            send,
            window: None,
            frame: None,
            previous: Target::foreground(),
            unusable: Rc::default(),
            notice,
        }
    }

    fn show_panel(&mut self, face: &Face, region: Rect, monitors: &[Monitor]) {
        let made = self.window.is_none();
        if made {
            match create_tool_window(ToolWindow::Active, ScrollPanelWindow::new) {
                Ok(window) => {
                    apply_theme!(&window, &self.theme);
                    wire(&window, &self.send);
                    tips(&window);
                    self.window = Some(window);
                }
                Err(error) => {
                    tracing::warn!(%error, "the capture panel was not made");
                    return;
                }
            }
        }
        let Some(window) = &self.window else {
            return;
        };
        set_face(window, face);
        let size = |monitor| {
            physical(
                window.get_natural_width(),
                window.get_natural_height(),
                monitor,
            )
        };
        let Some((at, overlaps)) = place::panel(region, monitors, size) else {
            return;
        };
        if self.unusable.get() {
            return;
        }
        if !made {
            move_to(window.window(), at);
            return;
        }
        let (unusable, notice) = (self.unusable.clone(), self.notice.clone());
        settle(window, at, move |window, handle, excluded| {
            if !excluded && overlaps {
                unusable.set(true);
                let _ = window.hide();
                notice(HIDDEN);
                return;
            }
            if let Some(target) = Target::from_window(handle) {
                target.activate();
            }
            window.invoke_grab_focus();
        });
    }

    fn show_frame(&mut self, face: &Face, region: Rect, monitors: &[Monitor]) {
        let (Some(lost), Some(monitor)) = (face.frame, place::home(region, monitors)) else {
            self.frame = None;
            return;
        };
        let edges = place::edges(region, monitor, lost);
        if let Some(frame) = &mut self.frame {
            for (window, at) in frame.edges.iter().zip(edges) {
                window.set_lost(lost);
                move_to(window.window(), at);
            }
        } else {
            let mut made = Vec::new();
            for at in edges {
                let Ok(window) = create_tool_window(ToolWindow::Inactive, ScrollEdgeWindow::new)
                else {
                    tracing::warn!("the capture frame was not made");
                    return;
                };
                apply_theme!(&window, &self.theme);
                window.set_lost(lost);
                settle(&window, at, |window, handle, _| {
                    click_through(window, handle)
                });
                made.push(OnScreen(window));
            }
            let Ok(edges) = <[OnScreen<ScrollEdgeWindow>; 4]>::try_from(made) else {
                return;
            };
            self.frame = Some(Frame { edges, chip: None });
        }
        self.show_chip(lost, region, monitor);
    }

    fn show_chip(&mut self, lost: bool, region: Rect, monitor: Monitor) {
        let Some(frame) = &mut self.frame else {
            return;
        };
        let made = frame.chip.is_none();
        if made && let Ok(chip) = create_tool_window(ToolWindow::Inactive, ScrollChipWindow::new) {
            apply_theme!(&chip, &self.theme);
            frame.chip = Some(OnScreen(chip));
        }
        let Some(chip) = &frame.chip else {
            return;
        };
        let size = format!("{} \u{d7} {}", region.width, region.height);
        chip.set_text(if lost {
            "Match lost".into()
        } else {
            size.into()
        });
        chip.set_lost(lost);
        let size = physical(chip.get_natural_width(), chip.get_natural_height(), monitor);
        match place::chip(region, monitor, size) {
            None => frame.chip = None,
            Some(at) if made => settle(&chip.0, at, |chip, handle, _| click_through(chip, handle)),
            Some(at) => move_to(chip.window(), at),
        }
    }
}

/// The frame never takes a click or the keyboard.
fn click_through<T: ComponentHandle>(component: &T, handle: isize) {
    use slint::winit_030::WinitWindowAccessor;
    let styled = tt_win::window_style::set_no_activate(handle)
        .and_then(|()| tt_win::window_style::set_tool_window(handle));
    if let Err(error) = styled {
        tracing::debug!(%error, "the capture frame was not styled");
    }
    component.window().with_winit_window(|native| {
        if let Err(error) = native.set_cursor_hittest(false) {
            tracing::debug!(%error, "the capture frame takes clicks");
        }
    });
}

impl ScrollView for Panel {
    fn show(&mut self, face: &Face, region: Rect, monitors: &[Monitor]) {
        self.show_frame(face, region, monitors);
        self.show_panel(face, region, monitors);
    }

    fn thumbnail(&mut self, picture: &Picture) {
        if let Some(window) = &self.window {
            window.set_preview(crate::output::resample::image(
                picture.width(),
                picture.height(),
                picture.bgra(),
            ));
        }
    }

    fn hide(&mut self) {
        self.frame = None;
        self.close_panel();
    }
}

impl Panel {
    fn close_panel(&mut self) {
        let Some(window) = self.window.take() else {
            return;
        };
        let had_keyboard = crate::native::handle(window.window())
            .and_then(Target::from_window)
            .is_some_and(|own| own.is_foreground());
        release_modifiers(window.window());
        if let Err(error) = window.hide() {
            tracing::warn!(%error, "the capture panel was not hidden");
        }
        if had_keyboard && let Some(previous) = &self.previous {
            previous.activate();
        }
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.close_panel();
    }
}
