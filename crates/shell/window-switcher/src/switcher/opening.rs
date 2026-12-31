//! Reading the windows and making the window of one opening.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Arc, PoisonError};
use std::time::Instant;

use slint::{ComponentHandle, Timer};
use tt_core::Hotkey;
use tt_core::switcher::{Effect, Event, Frame, Mode, Open, Session, Snapshot, WindowList, text};
use tt_ui::{ToolWindow, apply_theme, create_tool_window};
use tt_win::window_style::Rect;

use super::{Inner, Opening};
use crate::preview::Preview;
use crate::system::{Deliver, IconJob, IconSizes, Loaded, Screen};
use crate::ui::{SwitcherData, SwitcherWindow, Tokens};
use crate::view::View;

/// Logical icon sides for list rows, caption, and preview stand-in.
const ROW_ICON: f32 = 22.0;
const ROW_ICON_DENSE: f32 = 20.0;
const CAPTION_ICON: f32 = 40.0;
const PREVIEW_ICON: f32 = 64.0;

fn icon_sizes(dense: bool, scale: f32) -> IconSizes {
    let px = |logical: f32| (logical * scale).round().max(1.0) as u32;
    IconSizes {
        row: px(if dense { ROW_ICON_DENSE } else { ROW_ICON }),
        caption: px(CAPTION_ICON),
        preview: px(PREVIEW_ICON),
    }
}

/// Centred in the work area, in physical px.
fn placement(screen: Screen, frame: Frame) -> Rect {
    let px = |logical: f32| (logical * screen.scale).round() as i32;
    let (width, height) = (px(frame.width), px(frame.height));
    Rect {
        x: screen.work.x + (screen.work.width - width) / 2,
        y: screen.work.y + (screen.work.height - height) / 2,
        width,
        height,
    }
}

fn icon_jobs(list: &WindowList, snapshot: &Snapshot) -> Vec<IconJob> {
    list.apps
        .iter()
        .filter_map(|app| {
            let window = app.windows.first()?.id;
            let raw = snapshot.windows.iter().find(|w| w.window == window)?;
            Some(IconJob {
                identity: app.identity.clone(),
                window,
                app_id: raw
                    .window_app_id
                    .clone()
                    .or_else(|| raw.process_app_id.clone()),
                exe: raw.exe.clone(),
            })
        })
        .collect()
}

impl Inner {
    pub(super) fn open(self: &Rc<Self>, open: Open, chord: Hotkey, at: Instant) {
        let Some((list, snapshot)) = self.read_windows() else {
            self.host.notice(text::COULD_NOT_LIST);
            return;
        };
        let Some(screen) = self.system.screen() else {
            self.host.notice(text::COULD_NOT_OPEN);
            return;
        };
        let counts: Vec<usize> = list.apps.iter().map(|app| app.windows.len()).collect();
        let frame = Frame::new(
            screen.work.width as f32 / screen.scale,
            screen.work.height as f32 / screen.scale,
            &counts,
        );
        tracing::debug!(
            windows = list.len(),
            apps = counts.len(),
            took = ?at.elapsed(),
            "windows read"
        );
        let jobs = icon_jobs(&list, &snapshot);
        let (session, effects) = Session::open(list, open, chord.modifiers(), at);
        let ui = match create_tool_window(ToolWindow::Active, SwitcherWindow::new) {
            Ok(ui) => ui,
            Err(error) => {
                tracing::error!(%error, "switcher window not made");
                self.host.notice(text::COULD_NOT_OPEN);
                return;
            }
        };
        let sizes = icon_sizes(frame.dense, screen.scale);
        let opening = self.opening(ui, session, chord, frame, screen.scale, sizes);
        let opening = Rc::new(Opening {
            original: snapshot.foreground,
            at: placement(screen, frame),
            ..opening
        });
        self.render(&opening);
        self.wire(&opening);
        *self.current.borrow_mut() = Some(opening.clone());
        self.show(&opening, effects);
        self.system.load(jobs, sizes, deliver(&opening));
    }

    fn read_windows(&self) -> Option<(WindowList, Snapshot)> {
        // first: the popup goes, and its window would be the one to return to
        let origin = self.host.close_quick_access();
        let mut snapshot = self.system.read()?;
        if let Some(origin) = origin {
            snapshot.foreground = origin;
        }
        let list = WindowList::build(&snapshot, &self.host.excluded_windows());
        Some((list, snapshot))
    }

    fn opening(
        &self,
        ui: SwitcherWindow,
        session: Session,
        chord: Hotkey,
        frame: Frame,
        scale: f32,
        sizes: IconSizes,
    ) -> Opening {
        apply_theme!(&ui, &self.host.appearance());
        let motion = self.system.animations();
        ui.global::<SwitcherData<'_>>().set_motion(motion);
        Opening {
            view: RefCell::new(View::new(&ui, frame, scale, sizes)),
            ui,
            session: RefCell::new(session),
            preview: RefCell::new(Preview::default()),
            handle: Cell::new(None),
            revealed: Cell::new(false),
            queue: RefCell::new(VecDeque::new()),
            running: Cell::new(false),
            original: 0,
            chord,
            at: Rect::default(),
            motion,
            paint_timer: Timer::default(),
            retry_timer: Timer::default(),
            composing: Cell::new(false),
            inbox: Arc::default(),
        }
    }

    /// Shows the unpainted window; `effects` of the opening run once it is native.
    fn show(self: &Rc<Self>, opening: &Rc<Opening>, effects: Vec<Effect>) {
        let inner = Rc::downgrade(self);
        let weak = Rc::downgrade(opening);
        let ready = Box::new(move |handle| {
            if let (Some(inner), Some(opening)) = (inner.upgrade(), weak.upgrade()) {
                inner.guard(|inner| inner.ready(&opening, handle, effects));
            }
        });
        if let Err(error) = self.system.show(&opening.ui, opening.at, ready) {
            tracing::error!(%error, "switcher window not shown");
            self.host.notice(text::COULD_NOT_OPEN);
            self.close(opening);
        }
    }

    fn ready(self: &Rc<Self>, opening: &Rc<Opening>, handle: Option<isize>, effects: Vec<Effect>) {
        // closed before the window was there
        if !self.current().is_some_and(|c| Rc::ptr_eq(&c, opening)) {
            return;
        }
        let Some(handle) = handle else {
            self.host.notice(text::COULD_NOT_OPEN);
            self.close(opening);
            return;
        };
        opening.handle.set(Some(handle));
        // hotkeys may have asked for a paint before there was a window
        self.reveal(opening);
        for effect in effects {
            // taking the focus may already have switched, or given up
            if opening.session.borrow().mode() == Mode::Closed {
                break;
            }
            self.run(opening, effect);
        }
    }

    /// Takes what the worker left.
    pub(super) fn loaded(self: &Rc<Self>, opening: &Rc<Opening>) {
        let items: Vec<Loaded> = opening
            .inbox
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain(..)
            .collect();
        for item in items {
            match item {
                Loaded::Facts(snapshot) => {
                    // the session's own effect is only a refresh, done below
                    opening.session.borrow_mut().enrich(&snapshot);
                }
                Loaded::Icon(set) => {
                    let mut view = opening.view.borrow_mut();
                    view.add_icon(set.identity, &set.row, &set.caption, &set.preview);
                }
            }
        }
        self.render(opening);
    }

    pub(super) fn clicked(self: &Rc<Self>, opening: &Rc<Opening>, index: i32) {
        let window = opening.view.borrow().id(index);
        if let Some(window) = window {
            self.feed(opening, Event::Clicked(window));
        }
    }
}

/// How the worker hands results to the window of this opening.
fn deliver(opening: &Opening) -> Deliver {
    let inbox = Arc::clone(&opening.inbox);
    let ui = opening.ui.as_weak();
    Box::new(move |loaded| {
        inbox
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(loaded);
        // the window is gone after closing; the result goes with it
        let _ = ui.upgrade_in_event_loop(|ui| ui.global::<SwitcherData<'_>>().invoke_loaded());
    })
}
