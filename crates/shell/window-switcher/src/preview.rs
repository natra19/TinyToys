//! Live DWM thumbnail lifecycle across all Quick Switch layouts:
//!
//! - `List`: fixed preview slot with 80 ms cross-fade (keeps the old thumbnail underneath until
//!   the new one is fully opaque, with at most one extra thumbnail during cross-fade; drops all
//!   immediately for minimized/off-screen/refused windows).
//! - `Columns`: every visible column keeps its own live thumbnail at all times (small when slim,
//!   large when wide), moved/scaled via `DwmUpdateThumbnailProperties` on the single motion clock
//!   without ever dropping or re-registering during column motion; selecting another window in the
//!   same column cross-fades over 80 ms with at most one extra thumbnail.
//! - `Thumbnails`: unchanged visible-card registration.
//! - `Compact`: no thumbnails.
//! - Everything is unregistered immediately on close or panic.

mod columns;

use columns::ColumnSlot;
pub(crate) use columns::ColumnWish;

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use slint::{Timer, TimerMode};
use tt_core::switcher::RectF;

use crate::system::PreviewHandle;

/// One window thumbnail as `List` or `Thumbnails` wants it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Wish {
    pub(crate) window: isize,
    pub(crate) area: RectF,
}

/// Until the opening fade is over.
const OPENING: Duration = Duration::from_millis(100);
/// Coalescing delay for rapid pointer sweeps in `List` mode.
const HOVER_COALESCE: Duration = Duration::from_millis(35);
/// Cross-fade duration (ms) for `List` and same-column `Columns` window changes.
const CROSSFADE_MS: f64 = 80.0;
/// DWM thumbnail opacity fade-in step for `List`: 5 x 16 ms = 80 ms ease-out steps.
const FADE_STEP: Duration = Duration::from_millis(16);
const FADE_OPACITIES: [u8; 5] = [64, 128, 184, 228, 255];

struct LiveThumb {
    window: isize,
    area: RectF,
    handle: Box<dyn PreviewHandle>,
}

#[derive(Default)]
pub(crate) struct Preview {
    wishes: Vec<Wish>,
    settled: bool,
    live: Vec<LiveThumb>,
    /// In `List` mode, the previous live thumbnail kept underneath during an 80 ms cross-fade
    /// so no stand-in icon flashes between two live pictures.
    list_base: Option<LiveThumb>,
    /// In `Columns` mode, live thumbnail slot per visible app index.
    columns: HashMap<usize, ColumnSlot>,
    settle: Timer,
    fade: Timer,
    fade_step: usize,
}

impl Preview {
    pub(crate) fn is_settled(&self) -> bool {
        self.settled
    }

    pub(crate) fn is_live(&self) -> bool {
        !self.live.is_empty() || self.list_base.is_some() || !self.columns.is_empty()
    }

    /// True while a single `List` preview is fading in from NO previous live picture (e.g.
    /// opening or after a minimized window). During a live-to-live cross-fade `list_base` is
    /// opaque underneath, so this is `false` and the stand-in icon stays hidden.
    pub(crate) fn is_fading(&self) -> bool {
        self.fade.running() && self.list_base.is_none()
    }

    pub(crate) fn live_windows(&self) -> HashSet<isize> {
        self.live.iter().map(|entry| entry.window).collect()
    }

    /// Apps in `Columns` mode that currently have at least one live thumbnail registered.
    pub(crate) fn live_column_apps(&self) -> HashSet<usize> {
        self.columns
            .iter()
            .filter_map(|(&app, slot)| {
                (slot.current.is_some() || slot.base.is_some()).then_some(app)
            })
            .collect()
    }

    /// Removes all thumbnails, stops every timer, and resets opening state.
    pub(crate) fn release(&mut self) {
        self.settle.stop();
        self.fade.stop();
        self.fade_step = 0;
        self.wishes.clear();
        self.settled = false;
        self.live.clear();
        self.list_base = None;
        self.columns.clear();
    }

    /// Arms or settles the opening wait in `Columns` mode (100 ms when `motion` is on;
    /// immediate when `motion` is off). Returns `true` when column thumbnails may sync now.
    pub(crate) fn prepare_columns(
        &mut self,
        revealed: bool,
        motion: bool,
        on_ready: impl Fn() + 'static,
    ) -> bool {
        if !revealed {
            self.settle.stop();
            self.columns.clear();
            return false;
        }
        if self.settled {
            return true;
        }
        if motion {
            if !self.settle.running() {
                self.settle.start(TimerMode::SingleShot, OPENING, on_ready);
            }
            return false;
        }
        self.settled = true;
        true
    }

    /// Marks the opening fade finished so `sync_columns` may register thumbnails.
    pub(crate) fn mark_settled(&mut self) {
        self.settled = true;
        self.settle.stop();
    }

    /// Takes the new desired thumbnails for `List` or `Thumbnails`. `on_ready` is scheduled
    /// when waiting for the opening fade or coalescing a pointer hover sweep.
    /// Returns `true` when thumbnails should be synced immediately.
    pub(crate) fn update(
        &mut self,
        wishes: Vec<Wish>,
        motion: bool,
        from_hover: bool,
        on_ready: impl Fn() + 'static,
    ) -> bool {
        if wishes.is_empty() {
            self.settle.stop();
            self.fade.stop();
            self.wishes.clear();
            self.live.clear();
            self.list_base = None;
            return false;
        }

        let already_matches = self.list_base.is_none()
            && self.live.len() == wishes.len()
            && self
                .live
                .iter()
                .zip(&wishes)
                .all(|(live, wish)| live.window == wish.window && live.area == wish.area);
        let wishes_unchanged = self.wishes == wishes;
        self.wishes = wishes;

        if already_matches {
            self.settle.stop();
            return false;
        }

        if !self.settled {
            if motion {
                if !self.settle.running() {
                    self.settle.start(TimerMode::SingleShot, OPENING, on_ready);
                }
                return false;
            }
            self.settled = true;
            return true;
        }

        // In single-preview List mode, coalesce rapid pointer sweeps so only the latest row
        // registers a thumbnail.
        if from_hover && self.wishes.len() == 1 {
            if !wishes_unchanged || !self.settle.running() {
                self.settle
                    .start(TimerMode::SingleShot, HOVER_COALESCE, on_ready);
            }
            return false;
        }

        self.settle.stop();
        true
    }

    /// Syncs registered DWM thumbnails for `List` and `Thumbnails`.
    ///
    /// In `List` mode (`fade_in == true && wishes.len() == 1`), keeps the previous picture
    /// opaque underneath until the new picture reaches full opacity (80 ms cross-fade, at
    /// most one extra thumbnail).
    pub(crate) fn sync(
        &mut self,
        fade_in: bool,
        mut make: impl FnMut(Wish, u8) -> Option<Box<dyn PreviewHandle>>,
        on_fade_tick: impl Fn() + 'static,
    ) {
        self.settled = true;
        let wishes = self.wishes.clone();

        // Single-preview `List` cross-fade path.
        if fade_in && wishes.len() == 1 {
            let wish = wishes[0];
            if self.live.len() == 1
                && self.live[0].window == wish.window
                && self.live[0].area == wish.area
            {
                return;
            }
            // Stepped back to the base picture mid-fade: drop incoming and keep base opaque.
            if self
                .list_base
                .as_ref()
                .is_some_and(|b| b.window == wish.window && b.area == wish.area)
            {
                self.live.clear();
                if let Some(base) = self.list_base.take() {
                    base.handle.set_opacity(u8::MAX);
                    self.live.push(base);
                }
                self.fade.stop();
                return;
            }
            // Promote existing single live thumbnail to `list_base` if at the same slot;
            // otherwise drop any stale incoming thumbnail so at most ONE extra exists.
            if self.list_base.is_none() && self.live.len() == 1 && self.live[0].area == wish.area {
                self.list_base = self.live.pop();
            } else {
                self.live.clear();
                if self.list_base.as_ref().is_some_and(|b| b.area != wish.area) {
                    self.list_base = None;
                }
            }
            self.fade.stop();
            if let Some(handle) = make(wish, FADE_OPACITIES[0]) {
                self.live.push(LiveThumb {
                    window: wish.window,
                    area: wish.area,
                    handle,
                });
                self.fade_step = 1;
                self.fade
                    .start(TimerMode::Repeated, FADE_STEP, on_fade_tick);
            } else {
                // Refused by DWM: drop base too so stand-in icon shows for this window.
                self.list_base = None;
            }
            return;
        }

        // Non-fading `List` (motion off) or `Thumbnails` grid path.
        self.list_base = None;
        let prev_len = self.live.len();
        self.live.retain(|entry| {
            wishes
                .iter()
                .any(|w| w.window == entry.window && w.area == entry.area)
        });
        if self.live.len() != prev_len {
            self.fade.stop();
        }
        for wish in wishes {
            let exists = self
                .live
                .iter()
                .any(|entry| entry.window == wish.window && entry.area == wish.area);
            if !exists && let Some(handle) = make(wish, u8::MAX) {
                self.live.push(LiveThumb {
                    window: wish.window,
                    area: wish.area,
                    handle,
                });
            }
        }
    }

    /// Advances the 80 ms `List` DWM opacity cross-fade by one step; drops `list_base` and
    /// stops the timer once full opacity is reached.
    pub(crate) fn step_fade(&mut self) -> bool {
        if self.live.is_empty() || self.fade_step >= FADE_OPACITIES.len() {
            self.list_base = None;
            self.fade.stop();
            return true;
        }
        let opacity = FADE_OPACITIES[self.fade_step];
        for entry in &self.live {
            entry.handle.set_opacity(opacity);
        }
        self.fade_step += 1;
        if self.fade_step >= FADE_OPACITIES.len() {
            self.list_base = None;
            self.fade.stop();
            return true;
        }
        false
    }
}
