//! The Screen picker and Window picker panels of the capture chrome.
//!
//! Previews in the Window picker reuse `tt_win::thumbnail::Thumbnail` and
//! `tt_core::switcher::fit_preview`; app icons reuse `tt_win::grab::window_icon`. Neither
//! runs before the panel opens, and everything stops or unregisters on drop. Window titles
//! never reach any log.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use slint::{
    ComponentHandle, Image, Model, ModelRc, PhysicalPosition, Rgba8Pixel, SharedPixelBuffer, Timer,
    VecModel,
};
use tt_core::capture::geometry::scale_px;
use tt_core::capture::{Point, Rect};
use tt_core::switcher::{RectF, fit_preview};
use tt_ui::{ToolWindow, apply_theme, create_tool_window};
use tt_win::thumbnail::Thumbnail;

use super::bind::{image, keys};
use super::shown::{Home, Shown, keep_in_work_live, move_to, reveal};
use super::{Chromes, Send, physical};
use crate::flow::{Action, Input, Monitor};
use crate::overlay::Event;
use crate::pick::{ScreenPick, WindowEntry, panel_place, step_window};
use crate::toolbar::{ScreenPicker, WindowPicker};
use crate::ui::{ScreenPickerWindow, ScreenTileItem, Tokens, WindowPickItem, WindowPickerWindow};

/// Padding around the live DWM thumbnail inside the preview well (logical px).
const PREVIEW_INSET: f32 = 6.0;

pub(super) struct ScreenPickerState {
    pub(super) model: ScreenPicker,
    pub(super) monitor: Rc<Cell<Monitor>>,
    pub(super) work: Rc<Cell<Rect>>,
    pub(super) dragged: Rc<RefCell<Option<Point>>>,
}

pub(super) struct WindowPickerState {
    pub(super) monitor: Monitor,
    pub(super) work: Rc<Cell<Rect>>,
    pub(super) all: Vec<WindowEntry>,
    pub(super) visible: Vec<WindowEntry>,
    pub(super) query: String,
    pub(super) selected: Option<usize>,
    pub(super) icons: HashMap<isize, Image>,
    pub(super) model: Rc<VecModel<WindowPickItem>>,
    pub(super) thumbnail: Option<(isize, Thumbnail)>,
    pub(super) icon_cancel: Arc<AtomicBool>,
    pub(super) dragged: Rc<RefCell<Option<Point>>>,
}

impl Drop for WindowPickerState {
    fn drop(&mut self) {
        self.icon_cancel.store(true, Ordering::Relaxed);
        // Unregisters the DWM thumbnail immediately.
        self.thumbnail = None;
    }
}

/// Fills `ScreenPickerWindow` from `picker`.
pub(in crate::module) fn set_screen_picker(window: &ScreenPickerWindow, picker: &ScreenPicker) {
    window.set_map_width(picker.map.map_width);
    window.set_map_height(picker.map.map_height);
    let tiles: Vec<ScreenTileItem> = picker
        .map
        .tiles
        .iter()
        .enumerate()
        .map(|(i, tile)| {
            let preview = picker
                .thumbs
                .per_monitor
                .get(i)
                .and_then(|p| p.as_ref())
                .map(image)
                .unwrap_or_default();
            ScreenTileItem {
                number: tile.number as i32,
                size_text: tile.size_text().into(),
                x: tile.x,
                y: tile.y,
                width: tile.width,
                height: tile.height,
                preview,
                active: picker.active == ScreenPick::Monitor(i),
                ticked: picker.ticked.contains(&i),
            }
        })
        .collect();
    window.set_tiles(ModelRc::new(VecModel::from(tiles)));
    let all_preview = picker.thumbs.all.as_ref().map(image).unwrap_or_default();
    window.set_all_preview(all_preview);
    window.set_all_size(picker.map.all_size_text().into());
    window.set_all_active(picker.active == ScreenPick::All);
    window.set_ticked_count(i32::try_from(picker.ticked.len()).unwrap_or(0));
}

/// Builds a `WindowPickItem` row for `entry`.
fn row_of(entry: &WindowEntry, icon: Option<&Image>, active: bool) -> WindowPickItem {
    WindowPickItem {
        title: entry.title.as_str().into(),
        subtitle: entry.subtitle.as_str().into(),
        icon: icon.cloned().unwrap_or_default(),
        has_icon: icon.is_some(),
        minimized: entry.minimized,
        blocked: entry.blocked,
        active,
    }
}

/// Populates `WindowPickerWindow` for headless tests or live updates.
pub(in crate::module) fn fill_window_picker(
    window: &WindowPickerWindow,
    entries: &[WindowEntry],
    selected: Option<usize>,
    icons: &HashMap<isize, Image>,
    query: &str,
) -> Rc<VecModel<WindowPickItem>> {
    let rows: Vec<WindowPickItem> = entries
        .iter()
        .enumerate()
        .map(|(i, entry)| row_of(entry, icons.get(&entry.id), selected == Some(i)))
        .collect();
    let model = Rc::new(VecModel::from(rows));
    window.set_items(ModelRc::from(model.clone()));
    update_counts_and_caption(window, entries, selected, query);
    model
}

fn update_counts_and_caption(
    window: &WindowPickerWindow,
    entries: &[WindowEntry],
    selected: Option<usize>,
    query: &str,
) {
    let capturable = entries.iter().filter(|e| !e.minimized).count();
    let count = match capturable {
        0 => "No capturable windows".to_owned(),
        1 => "1 window".to_owned(),
        n => format!("{n} windows"),
    };
    window.set_count_text(count.into());
    window.set_empty_text(
        if query.trim().is_empty() {
            "No windows to capture."
        } else {
            "No matching windows."
        }
        .into(),
    );
    if let Some(entry) = selected.and_then(|i| entries.get(i)) {
        window.set_preview_title(entry.title.as_str().into());
        window.set_preview_subtitle(entry.subtitle.as_str().into());
        window.set_preview_minimized(entry.minimized);
        window.set_preview_blocked(entry.blocked);
    } else {
        window.set_preview_title("".into());
        window.set_preview_subtitle("".into());
        window.set_preview_minimized(false);
        window.set_preview_blocked(false);
    }
}

fn drag_panel<T: ComponentHandle + 'static>(
    window: &T,
    monitor: Monitor,
    dragged: &Rc<RefCell<Option<Point>>>,
    dx: f32,
    dy: f32,
) {
    let scale = window.window().scale_factor();
    let px = |logical: f32| (logical * scale).round() as i32;
    let at = window.window().position();
    let size = window.window().size();
    let raw = Rect {
        origin: Point {
            x: at.x.saturating_add(px(dx)),
            y: at.y.saturating_add(px(dy)),
        },
        width: size.width,
        height: size.height,
    };
    let clamped = raw.clamped_into(monitor.work);
    window
        .window()
        .set_position(PhysicalPosition::new(clamped.origin.x, clamped.origin.y));
    *dragged.borrow_mut() = Some(clamped.origin);
}

fn apply_filter(state: &mut WindowPickerState, window: &WindowPickerWindow, query: &str) {
    state.query = query.to_owned();
    let needle = query.trim().to_lowercase();
    let active_id = state
        .selected
        .and_then(|i| state.visible.get(i))
        .map(|e| e.id);
    state.visible = state
        .all
        .iter()
        .filter(|e| needle.is_empty() || e.title.to_lowercase().contains(&needle))
        .cloned()
        .collect();
    state.selected = active_id
        .and_then(|id| state.visible.iter().position(|e| e.id == id))
        .or_else(|| state.visible.iter().position(|e| !e.minimized))
        .or_else(|| (!state.visible.is_empty()).then_some(0));
    state.model = fill_window_picker(
        window,
        &state.visible,
        state.selected,
        &state.icons,
        &state.query,
    );
    sync_thumbnail(state, window);
}

fn select_row(state: &mut WindowPickerState, window: &WindowPickerWindow, index: Option<usize>) {
    if state.selected == index {
        return;
    }
    let old = state.selected;
    state.selected = index;
    for changed in [old, index].into_iter().flatten() {
        if let Some(entry) = state.visible.get(changed) {
            state.model.set_row_data(
                changed,
                row_of(
                    entry,
                    state.icons.get(&entry.id),
                    state.selected == Some(changed),
                ),
            );
        }
    }
    update_counts_and_caption(window, &state.visible, state.selected, &state.query);
    sync_thumbnail(state, window);
}

/// Updates the single live DWM thumbnail for the highlighted non-minimised window.
fn sync_thumbnail(state: &mut WindowPickerState, window: &WindowPickerWindow) {
    let target = state
        .selected
        .and_then(|i| state.visible.get(i))
        .filter(|e| !e.minimized && !e.blocked)
        .map(|e| e.id);
    let Some(source) = target else {
        state.thumbnail = None;
        window.set_preview_live(false);
        return;
    };
    if cfg!(test) {
        state.thumbnail = None;
        window.set_preview_live(false);
        return;
    }
    let Some(dest) = crate::native::handle(window.window()) else {
        return;
    };
    let slot = RectF {
        x: window.get_preview_x() + PREVIEW_INSET,
        y: window.get_preview_y() + PREVIEW_INSET,
        width: (window.get_preview_width() - 2.0 * PREVIEW_INSET).max(1.0),
        height: (window.get_preview_height() - 2.0 * PREVIEW_INSET).max(1.0),
    };
    let scale = window.window().scale_factor();
    let existing = state
        .thumbnail
        .as_ref()
        .filter(|(id, _)| *id == source)
        .map(|(_, thumb)| thumb);
    if let Some(thumb) = existing
        && let Ok(source_size) = thumb.source_size()
        && let Some(at) = fit_preview(slot, scale, source_size)
        && thumb.show(at).is_ok()
    {
        window.set_preview_live(true);
        return;
    }
    state.thumbnail = None;
    match Thumbnail::register(dest, source) {
        Ok(thumb) => {
            if let Ok(source_size) = thumb.source_size()
                && let Some(at) = fit_preview(slot, scale, source_size)
                && thumb.show(at).is_ok()
            {
                state.thumbnail = Some((source, thumb));
                window.set_preview_live(true);
                return;
            }
        }
        Err(error) => {
            tracing::debug!(%error, "window picker thumbnail unavailable");
        }
    }
    window.set_preview_live(false);
}

type IconQueue = Arc<Mutex<Vec<(isize, tt_win::process::Icon)>>>;

fn spawn_icon_loader(
    entries: &[WindowEntry],
    dpi: u32,
    cancel: Arc<AtomicBool>,
    queue: IconQueue,
    window: slint::Weak<WindowPickerWindow>,
) {
    if cfg!(test) {
        return;
    }
    let jobs: Vec<(isize, u32)> = entries.iter().map(|e| (e.id, e.pid)).collect();
    if jobs.is_empty() {
        return;
    }
    let size = scale_px(20, (dpi * 100 + 48) / 96).clamp(16, 48);
    let _ = std::thread::Builder::new()
        .name("tt-capture-icons".into())
        .spawn(move || {
            for (id, pid) in jobs {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let Some(icon) = tt_win::grab::window_icon(id, pid, size) else {
                    continue;
                };
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                queue
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((id, icon));
                let _ = window.upgrade_in_event_loop(|window| window.invoke_icons_ready());
            }
        });
}

impl Chromes {
    pub(super) fn show_screen_picker(&mut self, picker: Option<ScreenPicker>) {
        let Some(picker) = picker else {
            self.screen_picker = None;
            return;
        };
        if let Some(shown) = &mut self.screen_picker {
            if shown.model.model != picker {
                set_screen_picker(&shown.window, &picker);
                if shown.model.dragged.borrow().is_none()
                    && shown.model.model.monitor != picker.monitor
                {
                    shown.model.monitor.set(picker.monitor);
                    shown.model.work.set(picker.monitor.work);
                    let size = physical(
                        shown.window.get_natural_width(),
                        shown.window.get_natural_height(),
                        picker.monitor,
                    );
                    move_to(shown.window.window(), panel_place(picker.monitor, size));
                }
                shown.model.model = picker;
            }
            return;
        }
        let Ok(window) = create_tool_window(ToolWindow::Inactive, ScreenPickerWindow::new) else {
            tracing::warn!("screen picker window was not made");
            return;
        };
        apply_theme!(&window, &self.theme);
        set_screen_picker(&window, &picker);
        let send = self.send.clone();
        window.on_pick_screen(move |idx| {
            if let Ok(idx) = usize::try_from(idx) {
                send(Event::Input(Input::Do(Action::PickScreen(idx))));
            }
        });
        let send = self.send.clone();
        window.on_toggle_screen(move |idx| {
            if let Ok(idx) = usize::try_from(idx) {
                send(Event::Input(Input::Do(Action::ToggleScreen(idx))));
            }
        });
        let send = self.send.clone();
        window.on_take_ticked(move || send(Event::Input(Input::Do(Action::TakeTickedScreens))));
        let send = self.send.clone();
        window.on_pick_all(move || send(Event::Input(Input::Do(Action::PickAllScreens))));
        let send = self.send.clone();
        window.on_hover_screen(move |idx| {
            if let Ok(idx) = usize::try_from(idx) {
                send(Event::Input(Input::Do(Action::HoverScreen(Some(
                    ScreenPick::Monitor(idx),
                )))));
            }
        });
        let send = self.send.clone();
        window.on_hover_all(move || {
            send(Event::Input(Input::Do(Action::HoverScreen(Some(
                ScreenPick::All,
            )))))
        });
        let send = self.send.clone();
        window.on_hover_none(move || send(Event::Input(Input::Do(Action::HoverScreen(None)))));
        window.on_key(keys(&self.send));
        let dragged = Rc::new(RefCell::new(None));
        let monitor = Rc::new(Cell::new(picker.monitor));
        let work = Rc::new(Cell::new(picker.monitor.work));
        let weak = window.as_weak();
        let monitor_cb = Rc::clone(&monitor);
        let dragged_cb = Rc::clone(&dragged);
        window.on_drag(move |dx, dy| {
            if let Some(window) = weak.upgrade() {
                drag_panel(&window, monitor_cb.get(), &dragged_cb, dx, dy);
            }
        });
        let size = physical(
            window.get_natural_width(),
            window.get_natural_height(),
            picker.monitor,
        );
        let at = panel_place(picker.monitor, size);
        keep_in_work_live(&window, Rc::clone(&work));
        reveal(&window, at, &self.send);
        self.screen_picker = Some(Shown {
            window,
            model: ScreenPickerState {
                model: picker,
                monitor,
                work,
                dragged,
            },
            home: self.home.clone(),
        });
    }

    pub(super) fn show_window_picker(&mut self, picker: Option<WindowPicker>) {
        let Some(picker) = picker else {
            self.window_picker = None;
            return;
        };
        if let Some(shown) = &mut self.window_picker {
            let mut state = shown.model.borrow_mut();
            let list_changed = state.all != picker.windows;
            if list_changed {
                state.all = picker.windows.clone();
                let query = state.query.clone();
                apply_filter(&mut state, &shown.window, &query);
            } else if let Some(active_id) = picker.active {
                let pos = state.visible.iter().position(|e| e.id == active_id);
                if pos.is_some() && pos != state.selected {
                    select_row(&mut state, &shown.window, pos);
                }
            }
            if state.dragged.borrow().is_none() && state.monitor != picker.monitor {
                state.monitor = picker.monitor;
                state.work.set(picker.monitor.work);
                let size = physical(
                    shown.window.get_natural_width(),
                    shown.window.get_natural_height(),
                    picker.monitor,
                );
                move_to(shown.window.window(), panel_place(picker.monitor, size));
            }
            return;
        }
        let Ok(window) = create_tool_window(ToolWindow::Inactive, WindowPickerWindow::new) else {
            tracing::warn!("window picker window was not made");
            return;
        };
        apply_theme!(&window, &self.theme);
        let initial_selected = picker
            .active
            .and_then(|id| picker.windows.iter().position(|e| e.id == id))
            .or_else(|| picker.windows.iter().position(|e| !e.minimized))
            .or_else(|| (!picker.windows.is_empty()).then_some(0));
        let icons = HashMap::new();
        let model = fill_window_picker(&window, &picker.windows, initial_selected, &icons, "");
        let cancel = Arc::new(AtomicBool::new(false));
        let dragged = Rc::new(RefCell::new(None));
        let work = Rc::new(Cell::new(picker.monitor.work));
        let state = Rc::new(RefCell::new(WindowPickerState {
            monitor: picker.monitor,
            work: Rc::clone(&work),
            all: picker.windows.clone(),
            visible: picker.windows.clone(),
            query: String::new(),
            selected: initial_selected,
            icons,
            model,
            thumbnail: None,
            icon_cancel: Arc::clone(&cancel),
            dragged: Rc::clone(&dragged),
        }));

        wire_window_picker(&window, &state, &self.send);

        let size = physical(
            window.get_natural_width(),
            window.get_natural_height(),
            picker.monitor,
        );
        let at = panel_place(picker.monitor, size);
        keep_in_work_live(&window, work);
        reveal(&window, at, &self.send);

        // Once the native HWND exists, register the initial DWM thumbnail.
        let state_ready = Rc::downgrade(&state);
        crate::native::when_made(&window, move |window, _| {
            let weak = window.as_weak();
            Timer::single_shot(Duration::ZERO, move || {
                if let (Some(window), Some(state)) = (weak.upgrade(), state_ready.upgrade()) {
                    sync_thumbnail(&mut state.borrow_mut(), &window);
                }
            });
        });

        let queue: IconQueue = Arc::default();
        let queue_cb = Arc::clone(&queue);
        let state_icons = Rc::downgrade(&state);
        window.on_icons_ready(move || {
            let Some(state_rc) = state_icons.upgrade() else {
                return;
            };
            let arrived: Vec<_> = {
                let mut guard = queue_cb.lock().unwrap_or_else(PoisonError::into_inner);
                std::mem::take(&mut *guard)
            };
            let mut state = state_rc.borrow_mut();
            for (id, icon) in arrived {
                let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(icon.width, icon.height);
                buf.make_mut_bytes().copy_from_slice(&icon.rgba);
                let img = Image::from_rgba8(buf);
                state.icons.insert(id, img.clone());
                if let Some(pos) = state.visible.iter().position(|e| e.id == id) {
                    let entry = &state.visible[pos];
                    state
                        .model
                        .set_row_data(pos, row_of(entry, Some(&img), state.selected == Some(pos)));
                }
            }
        });

        spawn_icon_loader(
            &picker.windows,
            picker.monitor.dpi,
            cancel,
            queue,
            window.as_weak(),
        );

        self.window_picker = Some(Shown {
            window,
            model: state,
            home: Home::clone(&self.home),
        });
    }
}

fn wire_window_picker(
    window: &WindowPickerWindow,
    state: &Rc<RefCell<WindowPickerState>>,
    send: &Send,
) {
    let weak = window.as_weak();
    let st = Rc::clone(state);
    let send_pick = send.clone();
    window.on_pick_window(move |idx| {
        let Ok(idx) = usize::try_from(idx) else {
            return;
        };
        let entry = st.borrow().visible.get(idx).cloned();
        if let Some(entry) = entry
            && !entry.minimized
        {
            send_pick(Event::Input(Input::Do(Action::PickWindow(entry.id))));
        }
        let _ = &weak;
    });

    let weak = window.as_weak();
    let st = Rc::clone(state);
    let send_hover = send.clone();
    window.on_hover_window(move |idx| {
        let Ok(idx) = usize::try_from(idx) else {
            return;
        };
        let Some(window) = weak.upgrade() else {
            return;
        };
        let id = {
            let mut st = st.borrow_mut();
            select_row(&mut st, &window, Some(idx));
            st.visible.get(idx).filter(|e| !e.minimized).map(|e| e.id)
        };
        send_hover(Event::Input(Input::Do(Action::HoverWindow(id))));
    });

    let weak = window.as_weak();
    let st = Rc::clone(state);
    let send_step = send.clone();
    window.on_step_window(move |delta| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let id = {
            let mut st = st.borrow_mut();
            let next = step_window(&st.visible, st.selected, delta);
            select_row(&mut st, &window, next);
            next.and_then(|i| st.visible.get(i))
                .filter(|e| !e.minimized)
                .map(|e| e.id)
        };
        send_step(Event::Input(Input::Do(Action::HoverWindow(id))));
    });

    let st = Rc::clone(state);
    let send_active = send.clone();
    window.on_pick_active(move || {
        let entry = {
            let st = st.borrow();
            st.selected.and_then(|i| st.visible.get(i)).cloned()
        };
        if let Some(entry) = entry
            && !entry.minimized
        {
            send_active(Event::Input(Input::Do(Action::PickWindow(entry.id))));
        }
    });

    let weak = window.as_weak();
    let st = Rc::clone(state);
    let send_filter = send.clone();
    window.on_filter_changed(move |query| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let id = {
            let mut st = st.borrow_mut();
            apply_filter(&mut st, &window, &query);
            st.selected
                .and_then(|i| st.visible.get(i))
                .filter(|e| !e.minimized)
                .map(|e| e.id)
        };
        send_filter(Event::Input(Input::Do(Action::HoverWindow(id))));
    });

    window.on_key(keys(send));

    let weak = window.as_weak();
    let st = Rc::clone(state);
    window.on_drag(move |dx, dy| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let (dragged, monitor) = {
            let st = st.borrow();
            (Rc::clone(&st.dragged), st.monitor)
        };
        drag_panel(&window, monitor, &dragged, dx, dy);
    });
}
