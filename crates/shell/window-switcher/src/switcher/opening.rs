//! Reading the windows and making the window of one opening.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Arc, PoisonError};
use std::time::Instant;

use slint::{ComponentHandle, Timer};
use tt_core::Hotkey;
use tt_core::settings::SwitcherLayout;
use tt_core::switcher::{
    Effect, Event, Frame, Mode, Open, PointerGuard, Session, Snapshot, WindowList, text,
};
use tt_ui::{ToolWindow, apply_theme, create_tool_window};
use tt_win::window_style::Rect;

use super::{Inner, Opening};
use crate::preview::Preview;
use crate::system::{Deliver, IconJob, IconSizes, Loaded, Screen};
use crate::tabs::TabLoader;
use crate::ui::{SwitcherData, SwitcherWindow, Tokens};
use crate::view::View;

/// Logical icon sides for list rows, caption, and preview stand-in.
const ROW_ICON: f32 = 22.0;
const ROW_ICON_DENSE: f32 = 20.0;
const CAPTION_ICON: f32 = 40.0;
const PREVIEW_ICON: f32 = 64.0;
const CARD_PREVIEW_ICON: f32 = 48.0;

fn icon_sizes(frame: Frame, scale: f32) -> IconSizes {
    let px = |logical: f32| (logical * scale).round().max(1.0) as u32;
    let row = if frame.dense || frame.mode == SwitcherLayout::Thumbnails {
        ROW_ICON_DENSE
    } else {
        ROW_ICON
    };
    let preview = match frame.grid {
        Some(g) if g.slot_height < 130.0 => CARD_PREVIEW_ICON,
        _ => PREVIEW_ICON,
    };
    IconSizes {
        row: px(row),
        caption: px(CAPTION_ICON),
        preview: px(preview),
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
        let layout = self.host.layout();
        let tabs_enabled = self.host.show_tabs() && layout != SwitcherLayout::Thumbnails;
        let tab_loader = TabLoader::new(tabs_enabled, &list, &snapshot, &*self.system);
        let frame = Frame::for_layout_with_tabs(
            layout,
            screen.work.width as f32 / screen.scale,
            screen.work.height as f32 / screen.scale,
            &counts,
            tab_loader.max_app_windows(&list),
        );
        tracing::debug!(
            windows = list.len(),
            apps = counts.len(),
            ?layout,
            took = ?at.elapsed(),
            "windows read"
        );
        let jobs = icon_jobs(&list, &snapshot);
        let (mut session, effects) = Session::open(list, open, chord.modifiers(), at);
        session.set_grid_columns(frame.grid.map(|g| g.cols));
        session.set_columns_mode(frame.mode == SwitcherLayout::Columns);
        session.set_fold_apps(matches!(
            frame.mode,
            SwitcherLayout::List | SwitcherLayout::Compact
        ));
        session.set_tabs_enabled(tabs_enabled);
        let ui = match create_tool_window(ToolWindow::Active, SwitcherWindow::new) {
            Ok(ui) => ui,
            Err(error) => {
                tracing::error!(%error, "switcher window not made");
                self.host.notice(text::COULD_NOT_OPEN);
                return;
            }
        };
        let sizes = icon_sizes(frame, screen.scale);
        let opening = self.opening(
            ui,
            session,
            tab_loader,
            chord,
            frame,
            screen.scale,
            sizes,
            self.system.now(),
        );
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

    #[allow(clippy::too_many_arguments)]
    fn opening(
        &self,
        ui: SwitcherWindow,
        session: Session,
        tabs: TabLoader,
        chord: Hotkey,
        frame: Frame,
        scale: f32,
        sizes: IconSizes,
        now: Instant,
    ) -> Opening {
        apply_theme!(&ui, &self.host.appearance());
        let motion = self.system.animations();
        ui.global::<SwitcherData<'_>>().set_motion(motion);
        Opening {
            view: RefCell::new(View::new(&ui, frame, scale, sizes, motion, now)),
            ui,
            session: RefCell::new(session),
            preview: RefCell::new(Preview::default()),
            tabs: RefCell::new(tabs),
            handle: Cell::new(None),
            revealed: Cell::new(false),
            queue: RefCell::new(VecDeque::new()),
            running: Cell::new(false),
            pointer: RefCell::new(PointerGuard::default()),
            pointer_pos: Cell::new(None),
            from_hover: Cell::new(false),
            original: 0,
            chord,
            at: Rect::default(),
            motion,
            paint_timer: Timer::default(),
            retry_timer: Timer::default(),
            column_open_timer: Timer::default(),
            tab_reveal_timer: Timer::default(),
            motion_timer: Timer::default(),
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
        // Ignore late worker deliveries once this opening has closed.
        if !self.current().is_some_and(|c| Rc::ptr_eq(&c, opening)) {
            return;
        }
        let items: Vec<Loaded> = opening
            .inbox
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain(..)
            .collect();
        let mut needs_render = false;
        let mut start_next_tab = false;
        for item in items {
            match item {
                Loaded::Facts(snapshot) => {
                    // the session's own effect is only a refresh, done below
                    opening.session.borrow_mut().enrich(&snapshot);
                    needs_render = true;
                }
                Loaded::Icon(set) => {
                    let mut view = opening.view.borrow_mut();
                    view.add_icon(set.identity, &set.row, &set.caption, &set.preview);
                    needs_render = true;
                }
                Loaded::Tabs {
                    window,
                    generation,
                    tabs,
                } => {
                    let accepted = opening
                        .tabs
                        .borrow_mut()
                        .on_loaded(window, generation, tabs);
                    if let Some((win, read_tabs)) = accepted {
                        start_next_tab = true;
                        let core_tabs = read_tabs.to_core();
                        let must_defer = opening.pointer_pos.get().is_some_and(|(px, py)| {
                            let view = opening.view.borrow();
                            view.hit_rect_at(px, py).is_some_and(|anchor| {
                                view.would_move_anchor(
                                    &opening.session.borrow(),
                                    win,
                                    &core_tabs,
                                    anchor,
                                )
                            })
                        });
                        if must_defer {
                            opening.tabs.borrow_mut().defer(win, read_tabs);
                        } else {
                            opening.tabs.borrow_mut().store_raw(win, read_tabs);
                            if opening.session.borrow_mut().set_window_tabs(win, core_tabs) {
                                needs_render = true;
                            }
                        }
                    }
                }
            }
        }
        if needs_render {
            self.render(opening);
        }
        if start_next_tab && opening.tabs.borrow().has_more_queued() {
            self.start_next_tab_read(opening);
        }
    }

    pub(super) fn clicked(self: &Rc<Self>, opening: &Rc<Opening>, index: i32) {
        if !self.is_current(opening) {
            return;
        }
        let window = opening.view.borrow().id(index);
        if let Some(window) = window {
            self.feed(opening, Event::Clicked(window));
        }
    }

    pub(super) fn app_clicked(self: &Rc<Self>, opening: &Rc<Opening>, index: i32) {
        if !self.is_current(opening) {
            return;
        }
        let window = opening.view.borrow().app_window(index);
        if let Some(window) = window {
            self.feed(opening, Event::Clicked(window));
        }
    }

    pub(super) fn column_clicked(self: &Rc<Self>, opening: &Rc<Opening>, app: i32) {
        if !self.is_current(opening) {
            return;
        }
        let window = opening.view.borrow().column_window(app);
        if let Some(window) = window {
            self.feed(opening, Event::Clicked(window));
        }
    }

    pub(super) fn tab_clicked(self: &Rc<Self>, opening: &Rc<Opening>, index: i32) {
        if !self.is_current(opening) {
            return;
        }
        // read before the switch: closing writes to the view
        let hit = opening.view.borrow().tab_at(index);
        if let Some((window, tab)) = hit {
            self.feed(opening, Event::ClickedTab { window, tab });
        }
    }

    /// Closes Quick Switch without switching or restoring the previous window, then opens
    /// the Quick Switch settings page.
    pub(super) fn open_settings(self: &Rc<Self>, opening: &Rc<Opening>) {
        if !self.is_current(opening) {
            return;
        }
        self.close(opening);
        self.host.open_settings();
    }
}

/// How the worker hands results to the window of this opening.
pub(super) fn deliver(opening: &Opening) -> Deliver {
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
