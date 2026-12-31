//! One pinned picture on screen. Zoom, opacity and place are its own business; copying, saving
//! and closing are its owner's.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::platform::windows::WindowExtWindows;
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{
    CloseRequestResponse, ComponentHandle, PhysicalPosition, Rgba8Pixel, SharedPixelBuffer, Timer,
};
use tt_core::Appearance;
use tt_core::capture::{Picture, Point, Rect};
use tt_ui::{ToolWindow, apply_theme, create_tool_window, release_modifiers};
use tt_win::window_style::{
    cursor_position, monitor_at, set_opacity, set_tool_window, set_topmost,
};

use super::Slot;
use super::state::{Layout, OPAQUE, anchored, faded, first_zoom, kept, layout, zoomed};
use crate::native::OnScreen;
use crate::output::{Workers, resample};
use crate::ui::{PinWindow, Tokens};

/// Logical sizes: the frame around the picture, and what the bar needs.
const BORDER: u32 = 2;
const LEAST: (u32, u32) = (248, 48);
/// Arrow keys move this far with Shift.
const BIG_STEP: i32 = 10;
/// Logical pixels of a zoomed pin that stay on the screen.
const KEEP: u32 = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PinEvent {
    Copy,
    Save,
    Close,
}

/// Where a pin appears.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Spot {
    pub work: Rect,
    pub dpi: u32,
    /// Where the picture was on screen; `None` centres it.
    pub origin: Option<Point>,
}

struct View {
    picture: Arc<Picture>,
    zoom: u32,
    opacity: u32,
    /// The scale the window was last laid out for.
    scale: f32,
    /// The zoom the image on screen was made for.
    painted: u32,
    /// A reduced copy is being made.
    painting: bool,
    /// The work area the pin appeared in.
    work: Rect,
}

/// What the callbacks of one pin change.
#[derive(Clone)]
struct Parts {
    view: Rc<RefCell<View>>,
    /// Reduced copies are made off the UI thread.
    painter: Rc<RefCell<Workers>>,
}

pub(crate) struct Pin {
    window: OnScreen<PinWindow>,
    parts: Parts,
    _slot: Slot,
}

impl Pin {
    /// Shows the picture without taking the keyboard.
    pub(crate) fn new(
        picture: Arc<Picture>,
        slot: Slot,
        spot: Spot,
        appearance: &Appearance,
        events: impl Fn(PinEvent) + 'static,
    ) -> Result<Self, slint::PlatformError> {
        let window = create_tool_window(ToolWindow::Inactive, PinWindow::new)?;
        apply_theme!(&window, appearance);
        let scale = spot.dpi as f32 / 96.0;
        let size = (picture.width(), picture.height());
        let work = spot.work;
        // an unknown screen limits nothing
        let room = if work.is_empty() {
            (u32::MAX, u32::MAX)
        } else {
            (work.width, work.height)
        };
        let view = Rc::new(RefCell::new(View {
            zoom: first_zoom(size, room),
            opacity: OPAQUE,
            scale,
            painted: 0,
            painting: false,
            work,
            picture,
        }));
        let painter = Rc::new(RefCell::new(Workers::named("capture-pin")));
        let pin = Self {
            window: OnScreen(window),
            parts: Parts { view, painter },
            _slot: slot,
        };
        pin.wire(Rc::new(events));
        let shown = lay_out(&pin.window, &mut pin.parts.view.borrow_mut(), scale);
        paint(&pin.window, &pin.parts);
        pin.window.window().set_position(place(spot, shown));
        pin.window.show()?;
        crate::native::when_made(&*pin.window, |window, handle| {
            for result in [set_tool_window(handle), set_topmost(handle, true)] {
                if let Err(error) = result {
                    tracing::warn!(%error, "a pinned picture was not styled");
                }
            }
            window
                .window()
                .with_winit_window(|native| native.set_skip_taskbar(true));
        });
        Ok(pin)
    }

    #[cfg(test)]
    pub(crate) fn window(&self) -> &PinWindow {
        &self.window
    }

    /// What a change of the monitor's scale does.
    #[cfg(test)]
    pub(crate) fn rescale(&self) {
        rescale(&self.window, &self.parts);
    }

    pub(crate) fn set_theme(&self, appearance: &Appearance) {
        apply_theme!(&*self.window, appearance);
    }

    /// The line under the picture, after Copy or Save.
    pub(crate) fn set_status(&self, text: &str, error: bool) {
        self.window.set_status(text.into());
        self.window.set_status_error(error);
    }

    fn wire(&self, events: Rc<dyn Fn(PinEvent)>) {
        let window = &*self.window;
        let later = |what: PinEvent| {
            let events = Rc::clone(&events);
            move || {
                let events = Rc::clone(&events);
                // the window may go: not from inside its own callback
                Timer::single_shot(Duration::ZERO, move || events(what));
            }
        };
        window.on_copy(later(PinEvent::Copy));
        window.on_save(later(PinEvent::Save));
        window.on_unpin(later(PinEvent::Close));
        let close = later(PinEvent::Close);
        window.window().on_close_requested(move || {
            close();
            CloseRequestResponse::KeepWindowShown
        });
        let (weak, parts) = (window.as_weak(), self.parts.clone());
        window.on_zoom_step(move |direction| {
            if let Some(window) = weak.upgrade() {
                zoom(&window, &parts, direction, None);
            }
        });
        let (weak, parts) = (window.as_weak(), self.parts.clone());
        window.on_zoom_at(move |direction, x, y| {
            if let Some(window) = weak.upgrade() {
                zoom(&window, &parts, direction, Some((x, y)));
            }
        });
        let (weak, parts) = (window.as_weak(), self.parts.clone());
        window.on_fade_step(move |direction| {
            if let Some(window) = weak.upgrade() {
                let mut view = parts.view.borrow_mut();
                view.opacity = faded(view.opacity, direction);
                let scale = view.scale;
                lay_out(&window, &mut view, scale);
                fade(&window, view.opacity);
            }
        });
        let (weak, parts) = (window.as_weak(), self.parts.clone());
        window.on_drag(move |dx, dy| {
            if let Some(window) = weak.upgrade() {
                let scale = window.window().scale_factor();
                let px = |logical: f32| (logical * scale).round() as i32;
                shift(&window, &parts, px(dx), px(dy));
            }
        });
        let (weak, parts) = (window.as_weak(), self.parts.clone());
        window.on_nudge(move |dx, dy, big| {
            if let Some(window) = weak.upgrade() {
                let step = if big { BIG_STEP } else { 1 };
                shift(&window, &parts, dx * step, dy * step);
            }
        });
        // a new scale: a move to another monitor, or a change in Windows' settings
        let (weak, parts) = (window.as_weak(), self.parts.clone());
        window.window().on_winit_window_event(move |_, event| {
            if matches!(event, WindowEvent::ScaleFactorChanged { .. }) {
                let (weak, parts) = (weak.clone(), parts.clone());
                // the window has its new scale after the event
                Timer::single_shot(Duration::ZERO, move || {
                    if let Some(window) = weak.upgrade() {
                        rescale(&window, &parts);
                    }
                });
            }
            EventResult::Propagate
        });
    }
}

impl Drop for Pin {
    fn drop(&mut self) {
        release_modifiers(self.window.window());
    }
}

/// Moves the window; on a monitor of another scale it is laid out again, so that 100 % stays
/// one picture pixel per screen pixel.
fn shift(window: &PinWindow, parts: &Parts, dx: i32, dy: i32) {
    let at = window.window().position();
    window
        .window()
        .set_position(PhysicalPosition::new(at.x + dx, at.y + dy));
    rescale(window, parts);
}

fn rescale(window: &PinWindow, parts: &Parts) {
    let scale = window.window().scale_factor();
    let (laid, work) = {
        let mut view = parts.view.borrow_mut();
        if scale == view.scale {
            return;
        }
        (lay_out(window, &mut view, scale), view.work)
    };
    let at = window.window().position();
    let keep = (KEEP as f32 * scale).round() as i64;
    let clamped = kept(
        (i64::from(at.x), i64::from(at.y)),
        laid.window,
        work_under(work),
        keep,
    );
    if clamped != (i64::from(at.x), i64::from(at.y)) {
        window
            .window()
            .set_position(PhysicalPosition::new(clamped.0 as i32, clamped.1 as i32));
    }
    paint(window, parts);
}

/// One step in or out. The picture point under `anchor`, or in the middle, stays on screen.
fn zoom(window: &PinWindow, parts: &Parts, direction: i32, anchor: Option<(f32, f32)>) {
    let (old, new, scale, work) = {
        let mut view = parts.view.borrow_mut();
        let size = (view.picture.width(), view.picture.height());
        let next = zoomed(size, view.zoom, direction);
        if next == view.zoom {
            return;
        }
        let scale = view.scale;
        let old = measure(&view, scale);
        view.zoom = next;
        (old, lay_out(window, &mut view, scale), scale, view.work)
    };
    paint(window, parts);
    let anchor = anchor.map_or(
        (i64::from(old.window.0) / 2, i64::from(old.window.1) / 2),
        |(x, y)| ((x * scale).round() as i64, (y * scale).round() as i64),
    );
    let at = window.window().position();
    let at = (i64::from(at.x), i64::from(at.y));
    let to = anchored(at, &old, &new, anchor);
    let keep = (KEEP as f32 * scale).round() as i64;
    let to = kept(to, new.window, work_under(work), keep);
    window
        .window()
        .set_position(PhysicalPosition::new(to.0 as i32, to.1 as i32));
}

/// The work area of the monitor under the pointer; tests keep the one the pin appeared in.
fn work_under(fallback: Rect) -> Rect {
    match cursor_position().and_then(monitor_at) {
        Ok(monitor) if !cfg!(test) => {
            let work = monitor.work;
            Rect::from_edges(
                i64::from(work.x),
                i64::from(work.y),
                i64::from(work.x) + i64::from(work.width),
                i64::from(work.y) + i64::from(work.height),
            )
        }
        _ => fallback,
    }
}

fn fade(window: &PinWindow, opacity: u32) {
    let Some(handle) = crate::native::handle(window.window()) else {
        return;
    };
    if let Err(error) = set_opacity(handle, opacity as u8) {
        tracing::debug!(%error, "a pinned picture stays opaque");
    }
}

fn measure(view: &View, scale: f32) -> Layout {
    let px = |logical: u32| (logical as f32 * scale).round() as u32;
    let size = (view.picture.width(), view.picture.height());
    layout(size, view.zoom, px(BORDER), (px(LEAST.0), px(LEAST.1)))
}

/// Sizes the window for the zoom. Returns the layout used.
fn lay_out(window: &PinWindow, view: &mut View, scale: f32) -> Layout {
    let laid = measure(view, scale);
    view.scale = scale;
    let logical = |physical: u32| physical as f32 / scale;
    window.set_wanted_width(logical(laid.window.0));
    window.set_wanted_height(logical(laid.window.1));
    window.set_picture_x(logical(laid.x));
    window.set_picture_y(logical(laid.y));
    window.set_picture_width(logical(laid.picture.0));
    window.set_picture_height(logical(laid.picture.1));
    window.set_zoom_text(format!("{}%", view.zoom).into());
    window.set_opacity_text(format!("Opacity {}%", view.opacity).into());
    window.set_enlarged(view.zoom > 100);
    laid
}

/// Makes the image for the zoom on a worker: reduced below 100 %, else the whole picture, which
/// Slint enlarges. Until it comes, the image there is stretched. One at a time.
fn paint(window: &PinWindow, parts: &Parts) {
    let (picture, percent) = {
        let mut view = parts.view.borrow_mut();
        let percent = view.zoom.min(100);
        if view.painting || percent == view.painted {
            return;
        }
        view.painting = true;
        (Arc::clone(&view.picture), percent)
    };
    let weak = window.as_weak();
    let (view, painter) = (Rc::downgrade(&parts.view), Rc::downgrade(&parts.painter));
    parts.painter.borrow_mut().run(
        move || painted(&picture, percent),
        move |buffer| {
            let (Some(window), Some(view), Some(painter)) =
                (weak.upgrade(), view.upgrade(), painter.upgrade())
            else {
                return;
            };
            window.set_picture(slint::Image::from_rgba8(buffer));
            {
                let mut view = view.borrow_mut();
                view.painted = percent;
                view.painting = false;
            }
            // the zoom may have moved on meanwhile
            paint(&window, &Parts { view, painter });
        },
    );
}

fn painted(picture: &Picture, percent: u32) -> SharedPixelBuffer<Rgba8Pixel> {
    if percent >= 100 {
        return resample::buffer(picture.width(), picture.height(), picture.bgra());
    }
    let (width, height) = super::state::scaled((picture.width(), picture.height()), percent);
    let all = resample::Window {
        zoom: f64::from(percent) / 100.0,
        zoom_y: f64::from(percent) / 100.0,
        x: 0,
        y: 0,
        width,
        height,
    };
    resample::buffer(width, height, &resample::resample(picture, (0, 0), all))
}

/// The top left corner: the picture where it was, or in the middle, never off the monitor.
fn place(spot: Spot, laid: Layout) -> PhysicalPosition {
    let work = spot.work;
    let (x, y) = match spot.origin {
        Some(at) => (
            i64::from(at.x) - i64::from(laid.x),
            i64::from(at.y) - i64::from(laid.y),
        ),
        None => (
            work.left() + (i64::from(work.width) - i64::from(laid.window.0)) / 2,
            work.top() + (i64::from(work.height) - i64::from(laid.window.1)) / 2,
        ),
    };
    let inside = |value: i64, from: i64, to: i64, size: u32| {
        value.min(to - i64::from(size)).max(from) as i32
    };
    PhysicalPosition::new(
        inside(x, work.left(), work.right(), laid.window.0),
        inside(y, work.top(), work.bottom(), laid.window.1),
    )
}
