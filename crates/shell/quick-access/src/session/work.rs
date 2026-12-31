//! The workers of one opening: which targets exist, their icons, and the open windows.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};

use slint::ComponentHandle;

use tt_core::quick_access::{Target, can_be_running};
use tt_ui::pictures;
use tt_win::shell_items::{Icon, Presence, ShellTarget};

use super::Session;
use crate::state::{LINE, Row, State};
use crate::view::{MINI_ICON, PICKER_ICON, Picture, ROW_ICON, icon_px, slint_image};

/// Icons still to load. The worker takes from the front, so what moves there comes next.
pub(crate) type IconQueue = Arc<Mutex<VecDeque<(ShellTarget, u32)>>>;

/// Moves `first` to the front of the queue, in their order; the rest keep theirs.
fn promote(queue: &IconQueue, first: &[(ShellTarget, u32)]) {
    let mut queue = queue.lock().unwrap_or_else(PoisonError::into_inner);
    for key in first.iter().rev() {
        if let Some(at) = queue.iter().position(|queued| queued == key)
            && let Some(found) = queue.remove(at)
        {
            queue.push_front(found);
        }
    }
}

/// The installed apps among the lines in view, for a list scrolled by `scroll` (zero or
/// less) in a popup `height` high.
fn apps_in_view(state: &State, scroll: f32, height: f32, size: u32) -> Vec<(ShellTarget, u32)> {
    let first = (-scroll / LINE).max(0.0) as usize;
    let count = (height / LINE).ceil() as usize;
    let rows = state.rows().into_iter().skip(first).take(count);
    rows.filter_map(|row| match row {
        Row::App { app_id, .. } => state.shell_target(&Target::App(app_id)),
        _ => None,
    })
    .map(|target| (target, size))
    .collect()
}

impl Session {
    /// Puts the icons of the lines in view at the head of the list's queue: after the apps
    /// are read, and again whenever the popup is drawn while some are still to come.
    pub(super) fn promote_visible(&self) {
        let queue = self.listed.borrow().clone();
        if queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
        {
            return;
        }
        let size = icon_px(ROW_ICON, self.screen.scale);
        let visible = {
            let state = self.state.borrow();
            let Some(state) = state.as_ref().filter(|state| state.listing()) else {
                return;
            };
            apps_in_view(
                state,
                self.ui.global::<crate::ui::Qa>().get_list_scroll(),
                state.height,
                size,
            )
        };
        promote(&queue, &visible);
    }

    /// The icons of All apps and search: those in view first, then the rest.
    pub(super) fn load_listed(&self, wanted: Vec<(ShellTarget, u32)>) {
        let queue: IconQueue = Arc::new(Mutex::new(wanted.into()));
        *self.listed.borrow_mut() = queue.clone();
        self.promote_visible();
        self.load_queue(queue);
    }

    /// Looks up each pinned target and loads the icons that are not cached yet.
    pub(super) fn check_targets(&self) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        let (targets, icons) = {
            let state = self.state.borrow();
            let Some(state) = state.as_ref() else {
                return;
            };
            let cache = inner.icons.borrow();
            let mut icons = Vec::new();
            let scale = self.screen.scale;
            let tile_size = icon_px(state.metrics().icon, scale);
            for (g, group) in state.board().groups.iter().enumerate() {
                let loose = state.board().is_loose(g);
                for (i, item) in group.items.iter().enumerate() {
                    let Some(target) = state.shell_target(&item.target) else {
                        continue;
                    };
                    // the small icons of a folder's plate come from the large source too
                    let small = (!loose && i < 4).then(|| icon_px(MINI_ICON, scale));
                    let listed = [icon_px(ROW_ICON, scale)];
                    for size in [tile_size].into_iter().chain(small).chain(listed) {
                        let key = (target.clone(), size);
                        if !cache.contains_key(&key) && !icons.contains(&key) {
                            icons.push(key);
                        }
                    }
                }
            }
            (state.shell_targets(), icons)
        };
        self.check_existence(targets);
        self.load_icons(icons);
    }

    fn check_existence(&self, targets: Vec<ShellTarget>) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        if targets.is_empty() {
            return;
        }
        let (shell, relay) = (inner.desktop.shell(), inner.relay());
        let (stopped, id) = (self.stopped.clone(), self.id);
        inner.desktop.spawn(Box::new(move || {
            for target in targets {
                if stopped.load(Ordering::Relaxed) {
                    return;
                }
                let presence = shell.exists(&target);
                relay(Box::new(move |inner| {
                    if let Some(session) = inner.session_of(id) {
                        session.found(target, presence);
                    }
                }));
            }
        }));
    }

    fn found(&self, target: ShellTarget, presence: Presence) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        if presence == Presence::Missing {
            // its icon goes with it
            inner
                .icons
                .borrow_mut()
                .retain(|(cached, _), _| *cached != target);
        }
        self.change(|state| {
            if presence == Presence::Missing {
                state.missing.insert(target);
            } else {
                state.missing.remove(&target);
            }
        });
    }

    pub(super) fn load_icons(&self, wanted: Vec<(ShellTarget, u32)>) {
        self.load_queue(Arc::new(Mutex::new(wanted.into())));
    }

    /// One worker for the queue; it stops when the popup closes.
    fn load_queue(&self, queue: IconQueue) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        if queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
        {
            return;
        }
        let (shell, relay) = (inner.desktop.shell(), inner.relay());
        let (stopped, id) = (self.stopped.clone(), self.id);
        let card_size = icon_px(PICKER_ICON, self.screen.scale);
        inner.desktop.spawn(Box::new(move || {
            loop {
                let next = queue
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .pop_front();
                let Some((target, size)) = next else {
                    return;
                };
                if stopped.load(Ordering::Relaxed) {
                    return;
                }
                // a failed load keeps the generic icon and is tried again next time
                let Icon::Image(image) = shell.icon(&target, size) else {
                    continue;
                };
                let shadow = pictures::contact_shadow(&image.rgba, image.width, image.height);
                // Derive the 20-logical-px icon for the window-choice card off the UI thread.
                let card = (card_size != size).then(|| {
                    tt_core::resample::resize_rgba(
                        &image.rgba,
                        (image.width, image.height),
                        (card_size, card_size),
                    )
                    .map(|rgba| tt_win::shell_items::IconImage {
                        width: card_size,
                        height: card_size,
                        rgba,
                    })
                });
                relay(Box::new(move |inner| {
                    if let Some(session) = inner.session_of(id) {
                        let picture = Picture {
                            image: slint_image(&image),
                            shadow: shadow.map_or_else(Default::default, |s| s.image()),
                        };
                        let mut cache = inner.icons.borrow_mut();
                        cache.insert((target.clone(), size), picture);
                        if let Some(Some(small)) = card {
                            cache.entry((target, card_size)).or_insert_with(|| Picture {
                                image: slint_image(&small),
                                shadow: Default::default(),
                            });
                        }
                        drop(cache);
                        session.render();
                    }
                }));
            }
        }));
    }

    /// Reads the open windows once and marks the items that are running.
    pub(super) fn read_windows(&self, own: isize) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        let targets: Vec<ShellTarget> = {
            let state = self.state.borrow();
            let Some(state) = state.as_ref() else {
                return;
            };
            state
                .board()
                .groups
                .iter()
                .flat_map(|group| &group.items)
                .filter(|item| can_be_running(&item.target))
                .filter_map(|item| state.shell_target(&item.target))
                .collect()
        };
        if targets.is_empty() {
            return;
        }
        let (shell, relay) = (inner.desktop.shell(), inner.relay());
        let (stopped, id) = (self.stopped.clone(), self.id);
        inner.desktop.spawn(Box::new(move || {
            let windows = shell.windows(own);
            let mut exes: HashMap<ShellTarget, Option<PathBuf>> = HashMap::new();
            for target in targets {
                if stopped.load(Ordering::Relaxed) {
                    return;
                }
                exes.entry(target)
                    .or_insert_with_key(|target| shell.pinned_exe(target));
            }
            relay(Box::new(move |inner| {
                if let Some(session) = inner.session_of(id) {
                    session.change(|state| state.set_windows(&exes, windows));
                }
            }));
        }));
    }
}
