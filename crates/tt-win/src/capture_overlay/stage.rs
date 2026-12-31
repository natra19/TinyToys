//! The windows of the monitors and their bitmaps: created, painted, patched and destroyed.

use tt_core::capture::{Picture, Point, Rect};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{BitBlt, GdiFlush, GetDC, ReleaseDC, SRCCOPY, UpdateWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GWLP_USERDATA, SW_SHOWNA, SetWindowLongPtrW, ShowWindow,
};

use super::paint::{self, Canvas, Studio};
use super::scene::{self, Item, Monitor};
use super::theme::Theme;
use super::{Appearance, ScreenImage, View, window, worker};
use crate::frozen::{Shot, pixels};
use crate::screen_pick::overlay::{self, SessionWatch};

/// The window of one monitor, destroyed on drop. Lives on one thread.
struct Window {
    window: HWND,
    session: Option<SessionWatch>,
}

impl Window {
    fn id(&self) -> isize {
        self.window.0 as isize
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // Unregistered while the window still exists.
        self.session = None;
        // SAFETY: created on this thread (the type is not Send).
        unsafe {
            // Painting must not reach a bitmap that is about to be freed.
            SetWindowLongPtrW(self.window, GWLP_USERDATA, 0);
            if let Err(error) = DestroyWindow(self.window) {
                tracing::warn!(code = error.code().0, "could not destroy an overlay");
            }
        }
    }
}

pub(super) struct Stage {
    /// Declared before `canvases`: the windows go before their bitmaps.
    windows: Vec<Window>,
    canvases: Vec<Canvas>,
    studio: Studio,
}

impl Stage {
    pub(super) fn new(appearance: Appearance) -> Self {
        Self {
            windows: Vec::new(),
            canvases: Vec::new(),
            studio: Studio {
                theme: Theme::current(appearance),
                fonts: Default::default(),
            },
        }
    }

    /// One hidden, painted window per screen.
    pub(super) fn build(&mut self, screens: Vec<ScreenImage>) -> windows::core::Result<()> {
        if screens.is_empty() {
            return Err(windows::Win32::Foundation::E_INVALIDARG.into());
        }
        window::register_class()?;
        for screen in screens {
            let monitor = worker::monitor(&screen);
            let canvas = canvas(monitor, &screen.picture)?;
            let window = Window {
                window: overlay::create_popup(window::CLASS_NAME, canvas.bright.bounds())?,
                session: None,
            };
            // SAFETY: our own window; the DC lives longer than it, see the field order.
            unsafe { SetWindowLongPtrW(window.window, GWLP_USERDATA, canvas.back.dc().0 as isize) };
            self.canvases.push(canvas);
            self.windows.push(window);
        }
        let all: Vec<_> = self.canvases.iter().map(|c| c.monitor.bounds).collect();
        for (index, bounds) in all.into_iter().enumerate() {
            paint::compose(&mut self.canvases, index, bounds, &[], &mut self.studio);
        }
        Ok(())
    }

    /// Shows the windows without activating them.
    pub(super) fn show(&self) {
        for window in &self.windows {
            // SAFETY: our own window.
            unsafe {
                let _ = ShowWindow(window.window, SW_SHOWNA);
                let _ = UpdateWindow(window.window);
            }
        }
    }

    pub(super) fn watch_session(&mut self) {
        if let Some(first) = self.windows.first_mut() {
            first.session = SessionWatch::new(first.window);
        }
    }

    pub(super) fn windows(&self) -> impl Iterator<Item = HWND> {
        self.windows.iter().map(|w| w.window)
    }

    pub(super) fn owns(&self, window: isize) -> bool {
        self.windows.iter().any(|w| w.id() == window)
    }

    /// `preferred` when it is one of ours, else the first.
    pub(super) fn first_window(&self, preferred: isize) -> isize {
        if self.owns(preferred) {
            return preferred;
        }
        self.windows.first().map_or(0, Window::id)
    }

    /// The window of the monitor holding `at`, else the first.
    pub(super) fn first_window_at(&self, at: Option<Point>) -> isize {
        let here = self
            .canvases
            .iter()
            .position(|c| at.is_some_and(|p| c.monitor.bounds.contains(p)));
        here.and_then(|i| self.windows.get(i))
            .or(self.windows.first())
            .map_or(0, Window::id)
    }

    pub(super) fn scene(&mut self, view: &View) -> Vec<Item> {
        let monitors: Vec<Monitor> = self.canvases.iter().map(|c| c.monitor).collect();
        let Some(dc) = self.canvases.first().map(|c| c.back.dc()) else {
            return Vec::new();
        };
        let fonts = std::cell::RefCell::new(&mut self.studio.fonts);
        scene::build(view, &monitors, &|text, percent| {
            fonts.borrow_mut().width(dc, text, percent)
        })
    }

    /// Puts `picture` at `at` into the monitors it covers; returns what changed.
    pub(super) fn patch(&mut self, at: Point, picture: &Picture) -> Vec<Rect> {
        let area = Rect {
            origin: at,
            width: picture.width(),
            height: picture.height(),
        };
        let mut changed = Vec::new();
        for canvas in &mut self.canvases {
            let bounds = canvas.monitor.bounds;
            let Some(part) = area.intersect(bounds) else {
                continue;
            };
            // SAFETY: no preconditions. GDI must be done before the bits are written.
            let _ = unsafe { GdiFlush() };
            let target = canvas.bright.bgra_mut();
            let length = part.width as usize * 4;
            let offset = |of: Rect, row: usize| {
                let x = (i64::from(part.origin.x) - i64::from(of.origin.x)) as usize;
                let y = (i64::from(part.origin.y) - i64::from(of.origin.y)) as usize + row;
                (y * of.width as usize + x) * 4
            };
            for row in 0..part.height as usize {
                let (from, to) = (offset(area, row), offset(bounds, row));
                target[to..to + length].copy_from_slice(&picture.bgra()[from..from + length]);
            }
            changed.push(part);
        }
        changed
    }

    /// Composes the changed areas again, then puts them on screen.
    pub(super) fn repaint(&mut self, dirty: &[Rect], items: &[Item]) {
        // The magnifier shows the picture itself, which a patch may have changed.
        let loupes = items.iter().filter_map(|i| match i {
            Item::Loupe { rect, .. } => Some(*rect),
            _ => None,
        });
        let dirty: Vec<Rect> = dirty.iter().copied().chain(loupes).collect();
        let mut painted = Vec::new();
        for index in 0..self.canvases.len() {
            for &area in &dirty {
                let part = paint::compose(&mut self.canvases, index, area, items, &mut self.studio);
                painted.extend(part.map(|part| (index, part)));
            }
        }
        for (index, part) in painted {
            self.blit(index, part);
        }
    }

    fn blit(&self, index: usize, part: Rect) {
        let (Some(window), Some(canvas)) = (self.windows.get(index), self.canvases.get(index))
        else {
            return;
        };
        let (x, y) = (part.origin.x, part.origin.y);
        // SAFETY: the DC of our own window, released below; `part` is inside the buffer.
        unsafe {
            let target = GetDC(Some(window.window));
            let (width, height) = (part.width as i32, part.height as i32);
            let source = Some(canvas.back.dc());
            if let Err(error) = BitBlt(target, x, y, width, height, source, x, y, SRCCOPY) {
                tracing::debug!(code = error.code().0, "could not paint an overlay");
            }
            ReleaseDC(Some(window.window), target);
        }
    }

    pub(super) fn clear(&mut self) {
        self.windows.clear();
        self.canvases.clear();
    }
}

/// The two bitmaps of a monitor, with `picture` in the first.
fn canvas(monitor: Monitor, picture: &Picture) -> windows::core::Result<Canvas> {
    let invalid = || windows::core::Error::from(windows::Win32::Foundation::E_INVALIDARG);
    let bounds = pixels::to_window(monitor.bounds)
        .filter(|b| b.width > 0 && b.height > 0)
        .ok_or_else(invalid)?;
    let mut bright = Shot::new(bounds)?;
    let target = bright.bgra_mut();
    if target.len() != picture.bgra().len() {
        return Err(invalid());
    }
    target.copy_from_slice(picture.bgra());
    Ok(Canvas {
        monitor,
        bright,
        back: Shot::new(bounds)?,
    })
}
