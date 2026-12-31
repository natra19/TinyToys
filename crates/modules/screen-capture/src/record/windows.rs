//! The countdown, the bar and the frame as Slint windows left out of captures, the shortcuts
//! that exist only meanwhile, and the lock and sleep watch.

use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Timer, TimerMode};
use tt_core::Appearance;
use tt_core::capture::Rect;
use tt_ui::{ToolWindow, apply_theme, create_tool_window, release_modifiers};
use tt_win::focus::Target;
use tt_win::input::Modifiers;
use tt_win::session_watch::SessionWatch;
use tt_win::window_style;

mod native;

use native::{Keys, click_through, move_to, physical, settle};

use super::place;
use super::session::{Command, Face, Message, Phase, Post, RecordView, Taken};
use super::tape::Order;
use crate::flow::Monitor;
use crate::native::OnScreen;
use crate::scroll::home;
use crate::ui::{CountdownWindow, RecordBarWindow, RecordEdgeWindow, Tips, Tokens};

/// How often the running recording is looked at; only while one runs.
const REFRESH: Duration = Duration::from_millis(250);
const PAUSE: i32 = 1;
const DISCARD: i32 = 2;
const CANCEL: i32 = 3;

pub(crate) const COUNTDOWN_HINT: &str = "Recording starts. Esc cancels.";
const COUNTDOWN_CLICK: &str = "Recording starts. Click to cancel.";

fn phase_name(face: &Face) -> &'static str {
    match (face.asking, face.phase) {
        (true, _) => "confirm",
        (false, Phase::Counting | Phase::Starting) => "starting",
        (false, Phase::Recording) => "recording",
        (false, Phase::Paused) => "paused",
        (false, Phase::Saving) => "saving",
    }
}

pub(crate) fn set_face(window: &RecordBarWindow, face: &Face) {
    window.set_phase(phase_name(face).into());
    window.set_time(face.time.as_str().into());
    window.set_system_sound(face.system);
    window.set_microphone(face.microphone);
    window.set_sound_label(face.sound_label.as_str().into());
    window.set_hint(face.hint.as_str().into());
    window.set_footer(face.footer.as_str().into());
    window.set_pause_tip(face.pause_tip.as_str().into());
    window.set_stop_tip(face.stop_tip.as_str().into());
    window.set_discard_tip(face.discard_tip.as_str().into());
}

fn command(id: &str) -> Option<Command> {
    Some(match id {
        "pause" => Command::Pause,
        "stop" => Command::Stop,
        "discard" => Command::Discard,
        "keep" => Command::Keep,
        "confirm" => Command::ConfirmDiscard,
        _ => return None,
    })
}

struct Frame {
    edges: [Option<OnScreen<RecordEdgeWindow>>; 4],
}

pub(crate) struct Windows {
    theme: Appearance,
    post: Post,
    notice: Rc<dyn Fn(&str)>,
    countdown: Option<CountdownWindow>,
    countdown_state: Option<(u32, Rect, Monitor)>,
    cancel: Option<Keys>,
    tick: Timer,
    keys: Option<Keys>,
    refresh: Timer,
    bar: Option<RecordBarWindow>,
    frame: Option<Frame>,
    /// Whether Windows supports `WDA_EXCLUDEFROMCAPTURE` (Windows 10 2004+).
    can_exclude: Rc<std::cell::Cell<bool>>,
    /// Latest monitor layout, for clamping a dragged bar.
    monitors: Rc<std::cell::RefCell<Vec<Monitor>>>,
    /// Where the user dragged the recording bar, in physical pixels.
    bar_moved: Rc<std::cell::RefCell<Option<tt_core::capture::Point>>>,
    /// The bar would be in the video and is not shown.
    hidden: Rc<std::cell::Cell<bool>>,
    /// The window of another program, or of the app, that last had the keyboard: where it
    /// goes back to after the question.
    previous: Option<isize>,
    asking: bool,
    _watch: Option<SessionWatch>,
}

impl Windows {
    pub(crate) fn new(theme: Appearance, post: Post, notice: Rc<dyn Fn(&str)>) -> Self {
        let watcher = post.clone();
        let watch = SessionWatch::start(move |event| watcher(Message::Session(event)));
        if let Err(error) = &watch {
            tracing::warn!(%error, "a lock will not stop the recording");
        }
        Self {
            theme,
            post,
            notice,
            countdown: None,
            countdown_state: None,
            cancel: None,
            tick: Timer::default(),
            keys: None,
            refresh: Timer::default(),
            bar: None,
            frame: None,
            can_exclude: Rc::new(std::cell::Cell::new(true)),
            monitors: Rc::default(),
            bar_moved: Rc::default(),
            hidden: Rc::default(),
            previous: None,
            asking: false,
            _watch: watch.ok(),
        }
    }

    fn hold_escape(&self) -> (Option<Keys>, bool) {
        let mut cancel = Keys::new(&self.post, |id| {
            (id == CANCEL).then_some(Message::Command(Command::Discard))
        });
        let escape = cancel
            .as_mut()
            .is_some_and(|keys| keys.add(CANCEL, Modifiers::default(), 0x1B));
        (cancel, escape)
    }

    fn make_countdown(
        &self,
        left: u32,
        hint: &str,
        region: Rect,
        monitor: Monitor,
    ) -> Option<CountdownWindow> {
        let window = match create_tool_window(ToolWindow::Inactive, CountdownWindow::new) {
            Ok(window) => window,
            Err(error) => {
                tracing::warn!(%error, "no countdown window");
                return None;
            }
        };
        apply_theme!(&window, &self.theme);
        window.set_spoken("Recording in".into());
        crate::countdown::paint(&window, left, hint, monitor.dpi, &self.theme);
        let post = self.post.clone();
        window.on_cancelled(move || {
            let post = post.clone();
            // Queued: the window is not closed from inside its own callback.
            Timer::single_shot(Duration::ZERO, move || {
                post(Message::Command(Command::Discard));
            });
        });
        let size = physical(
            window.get_natural_width(),
            window.get_natural_height(),
            monitor,
        );
        let shown = settle(&window, place::countdown(region, size), |_, handle, _| {
            if let Err(error) = window_style::set_no_activate(handle) {
                tracing::debug!(%error, "the countdown can take the keyboard");
            }
        });
        shown.then_some(window)
    }

    fn show_countdown(&mut self, left: u32, region: Rect, monitors: &[Monitor]) -> bool {
        if self.countdown.is_none() {
            let Some(monitor) = home(region, monitors) else {
                return false;
            };
            let (keys, escape) = self.hold_escape();
            let hint = if escape {
                COUNTDOWN_HINT
            } else {
                COUNTDOWN_CLICK
            };
            let Some(window) = self.make_countdown(left, hint, region, monitor) else {
                return false;
            };
            self.cancel = keys;
            self.countdown = Some(window);
            self.countdown_state = Some((left, region, monitor));
            let post = self.post.clone();
            self.tick
                .start(TimerMode::Repeated, Duration::from_secs(1), move || {
                    post(Message::Tick);
                });
            return true;
        }
        if let (Some(window), Some((seconds, _, monitor))) =
            (&self.countdown, &mut self.countdown_state)
        {
            *seconds = left;
            let hint = window.get_hint();
            crate::countdown::paint(window, left, &hint, monitor.dpi, &self.theme);
        }
        true
    }

    /// Takes or lets go of `Esc` while the countdown shows, which says so.
    fn hold(&mut self, held: bool) {
        if self.countdown.is_none() || (held && self.cancel.is_some()) {
            return;
        }
        let (keys, escape) = if held {
            self.hold_escape()
        } else {
            (None, false)
        };
        self.cancel = keys;
        let hint = if escape {
            COUNTDOWN_HINT
        } else {
            COUNTDOWN_CLICK
        };
        if let (Some(window), Some((left, region, monitor))) =
            (&self.countdown, self.countdown_state)
        {
            crate::countdown::paint(window, left, hint, monitor.dpi, &self.theme);
            let size = physical(
                window.get_natural_width(),
                window.get_natural_height(),
                monitor,
            );
            move_to(window.window(), place::countdown(region, size));
        }
    }

    fn close_countdown(&mut self) {
        self.tick.stop();
        self.cancel = None;
        self.countdown_state = None;
        if let Some(window) = self.countdown.take()
            && let Err(error) = window.hide()
        {
            tracing::warn!(%error, "the countdown was not hidden");
        }
    }

    fn make_bar(&self) -> Option<RecordBarWindow> {
        let window = match create_tool_window(ToolWindow::Inactive, RecordBarWindow::new) {
            Ok(window) => window,
            Err(error) => {
                tracing::warn!(%error, "no recording bar");
                return None;
            }
        };
        apply_theme!(&window, &self.theme);
        let post = self.post.clone();
        window.on_act(move |id| {
            if let Some(command) = command(&id) {
                let post = post.clone();
                // Queued, so that no window is closed from inside its own callback.
                Timer::single_shot(Duration::ZERO, move || post(Message::Command(command)));
            }
        });
        let weak = window.as_weak();
        let monitors = Rc::clone(&self.monitors);
        let moved = Rc::clone(&self.bar_moved);
        window.on_drag(move |dx, dy| {
            let Some(window) = weak.upgrade() else {
                return;
            };
            let scale = window.window().scale_factor();
            let px = |logical: f32| (logical * scale).round() as i32;
            let at = window.window().position();
            let size = window.window().size();
            let raw = Rect {
                origin: tt_core::capture::Point {
                    x: at.x.saturating_add(px(dx)),
                    y: at.y.saturating_add(px(dy)),
                },
                width: size.width,
                height: size.height,
            };
            let clamped = place::clamp_bar(raw, &monitors.borrow());
            window.window().set_position(slint::PhysicalPosition::new(
                clamped.origin.x,
                clamped.origin.y,
            ));
            *moved.borrow_mut() = Some(clamped.origin);
        });
        tips(&window);
        Some(window)
    }

    fn show_bar(&mut self, face: &Face, region: Rect, monitors: &[Monitor]) -> bool {
        *self.monitors.borrow_mut() = monitors.to_vec();
        let made = self.bar.is_none();
        if made {
            self.bar = self.make_bar();
        }
        let Some(window) = &self.bar else {
            return false;
        };
        set_face(window, face);
        keep_previous(
            &mut self.previous,
            Target::foreground().map(|front| front.id()),
            crate::native::handle(window.window()),
        );
        let size = |monitor| {
            physical(
                window.get_natural_width(),
                window.get_natural_height(),
                monitor,
            )
        };
        let can_exclude = self.can_exclude.get();
        let Some((at, overlaps)) = place::bar(region, monitors, size, can_exclude) else {
            return false;
        };
        if self.hidden.get() {
            return true;
        }
        if made {
            let fallback = place::bar(region, monitors, size, false);
            let (hidden, notice, exclude_flag) = (
                self.hidden.clone(),
                self.notice.clone(),
                self.can_exclude.clone(),
            );
            let shown = settle(window, at, move |window, handle, excluded| {
                if !excluded {
                    exclude_flag.set(false);
                    if overlaps {
                        match fallback {
                            Some((other, false)) => move_to(window.window(), other),
                            _ => {
                                hidden.set(true);
                                let _ = window.hide();
                                notice(super::text::HIDDEN_BAR);
                                return;
                            }
                        }
                    }
                }
                if let Err(error) = window_style::set_tool_window(handle) {
                    tracing::debug!(%error, "the recording bar has a taskbar button");
                }
            });
            if !shown {
                self.bar = None;
                return false;
            }
        } else if let Some(origin) = *self.bar_moved.borrow() {
            let current = Rect {
                origin,
                width: at.width,
                height: at.height,
            };
            let clamped = place::clamp_bar(current, monitors);
            *self.bar_moved.borrow_mut() = Some(clamped.origin);
            move_to(window.window(), clamped);
        } else {
            move_to(window.window(), at);
        }
        self.follow_question(face.asking);
        true
    }

    /// The question takes the keyboard, with `Keep` focused, and gives it back.
    fn follow_question(&mut self, asking: bool) {
        if asking == self.asking {
            return;
        }
        self.asking = asking;
        let Some(window) = &self.bar else {
            return;
        };
        if asking {
            if let Some(target) =
                crate::native::handle(window.window()).and_then(Target::from_window)
            {
                target.activate();
            }
            window.invoke_focus_keep();
            return;
        }
        let own = crate::native::handle(window.window()).and_then(Target::from_window);
        // not when the user has gone elsewhere since
        if own.is_some_and(|own| own.is_foreground()) {
            release_modifiers(window.window());
            self.go_back();
        }
    }

    fn go_back(&self) {
        if let Some(previous) = self.previous.and_then(Target::from_window) {
            previous.activate();
        }
    }

    fn show_frame(&mut self, face: &Face, region: Rect, monitors: &[Monitor]) {
        let Some(monitor) = home(region, monitors) else {
            self.frame = None;
            return;
        };
        let paused = face.phase == Phase::Paused;
        const SIDES: [&str; 4] = ["top", "bottom", "left", "right"];
        let places = place::edges(region, monitor, self.can_exclude.get());
        let frame = self.frame.get_or_insert_with(|| Frame {
            edges: [None, None, None, None],
        });
        for ((slot, edge), side) in frame.edges.iter_mut().zip(places).zip(SIDES) {
            let Some(edge) = edge else {
                *slot = None;
                continue;
            };
            if let Some(window) = slot {
                window.set_paused(paused);
                window.set_side(side.into());
                move_to(window.window(), edge.rect);
                continue;
            }
            let Ok(window) = create_tool_window(ToolWindow::Inactive, RecordEdgeWindow::new) else {
                tracing::warn!("the recording frame was not made");
                continue;
            };
            apply_theme!(&window, &self.theme);
            window.set_paused(paused);
            window.set_side(side.into());
            let exclude_flag = self.can_exclude.clone();
            let inside = edge.inside;
            if settle(&window, edge.rect, move |window, handle, excluded| {
                if !excluded && inside {
                    exclude_flag.set(false);
                    let _ = window.hide();
                    return;
                }
                click_through(window, handle);
            }) {
                *slot = Some(OnScreen(window));
            }
        }
    }
}

/// Remembers who has the keyboard, unless that is our own bar.
pub(crate) fn keep_previous(
    previous: &mut Option<isize>,
    front: Option<isize>,
    own: Option<isize>,
) {
    if front.is_some() && front != own {
        *previous = front;
    }
}

/// The tooltip is a line under the bar, so that it needs no window of its own.
fn tips(window: &RecordBarWindow) {
    let tips = window.global::<Tips<'_>>();
    let weak = window.as_weak();
    tips.on_show(move |text, _, _| {
        if let Some(window) = weak.upgrade() {
            window.set_tip(text);
        }
    });
    let weak = window.as_weak();
    tips.on_hide(move || {
        if let Some(window) = weak.upgrade() {
            window.set_tip("".into());
        }
    });
}

impl RecordView for Windows {
    fn countdown(&mut self, left: Option<u32>, order: &Order, monitors: &[Monitor]) -> bool {
        match left {
            Some(left) => self.show_countdown(left, order.region, monitors),
            None => {
                self.close_countdown();
                true
            }
        }
    }

    fn escape(&mut self, held: bool) {
        self.hold(held);
    }

    fn running(&mut self, on: bool) -> Taken {
        if !on {
            self.keys = None;
            self.refresh.stop();
            return Taken::default();
        }
        let mut keys = Keys::new(&self.post, |id| match id {
            PAUSE => Some(Message::Command(Command::Pause)),
            DISCARD => Some(Message::Command(Command::Discard)),
            _ => None,
        });
        let alt_shift = Modifiers {
            alt: true,
            shift: true,
            ..Modifiers::default()
        };
        let all = Modifiers {
            ctrl: true,
            ..alt_shift
        };
        let taken = keys.as_mut().map_or(
            Taken {
                pause: true,
                discard: true,
            },
            |keys| Taken {
                pause: !keys.add(PAUSE, alt_shift, u16::from(b'E')),
                discard: !keys.add(DISCARD, all, u16::from(b'D')),
            },
        );
        self.keys = keys;
        let post = self.post.clone();
        self.refresh
            .start(TimerMode::Repeated, REFRESH, move || post(Message::Poll));
        taken
    }

    fn show(&mut self, face: &Face, order: &Order, monitors: &[Monitor]) -> bool {
        let ok = self.show_bar(face, order.region, monitors);
        if ok {
            self.show_frame(face, order.region, monitors);
        } else {
            self.frame = None;
        }
        ok
    }
}

impl Drop for Windows {
    fn drop(&mut self) {
        self.close_countdown();
        self.refresh.stop();
        self.frame = None;
        if let Some(window) = self.bar.take() {
            let target = crate::native::handle(window.window()).and_then(Target::from_window);
            let had_keyboard = target.is_some_and(|own| own.is_foreground());
            release_modifiers(window.window());
            if let Err(error) = window.hide() {
                tracing::warn!(%error, "the recording bar was not hidden");
            }
            if had_keyboard {
                self.go_back();
            }
        }
    }
}
