//! The real machine behind the engine: the frozen screen, the overlay and the windows.

use std::any::Any;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use tt_core::ModuleContext;
use tt_core::capture::document::TextRaster;
use tt_core::capture::names::Stamp;
use tt_core::capture::tone_map::tone_map;
use tt_core::capture::{Picture, Point, Rect};
use tt_win::capture_overlay::{Appearance, CaptureOverlay, CloseReason, OverlayEvent, ScreenImage};
use tt_win::focus::Target;
use tt_win::frozen::Frozen;
use tt_win::grab::{self, GrabError};
use tt_win::known_folders::{CaptureFolder, capture_folder};
use tt_win::session_watch::SessionWatch;
use tt_win::text_raster::GdiText;

use super::chrome::Chromes;
use super::engine::{Env, Windows};
use super::front::{Front, pick, taskbar};
use crate::flow::{Desk, Failure, Monitor, WindowError, WindowInfo};
use crate::overlay::{Event, Overlay, translate};
use crate::record::Choices;
use crate::record::ledger::Ledger;
use crate::record::making::MakingView;
use crate::record::session::{self, RecordView};
use crate::record::tape::{LiveStudio, Studio};
use crate::scroll::{Message, Panel, ScrollView, Started};

/// Longest wait for the compositor to take the closed overlay off the screen.
const OVERLAY_GONE: std::time::Duration = std::time::Duration::from_millis(250);

/// Hands an event of a capture to the UI thread.
pub(super) type Post = fn(u64, u64, Event);

pub(super) struct Live {
    pub(super) context: ModuleContext,
    /// The recovery list of recordings.
    pub(super) ledger: Ledger,
    /// Half made files that are only thrown away.
    pub(super) scraps: Ledger,
    /// Tells this run of the module from the one before.
    pub(super) run: u64,
    pub(super) post: Post,
}

fn failure(error: &GrabError) -> Failure {
    match error {
        GrabError::Memory => Failure::Memory,
        _ => Failure::Screen,
    }
}

struct LiveDesk {
    frozen: Frozen,
    monitors: Vec<Monitor>,
    windows: Vec<WindowInfo>,
}

impl Desk for LiveDesk {
    fn monitors(&self) -> &[Monitor] {
        &self.monitors
    }

    fn windows(&self) -> &[WindowInfo] {
        &self.windows
    }

    fn picture(&self, area: Rect) -> Result<Picture, Failure> {
        self.frozen.picture(area).map_err(|e| failure(&e))
    }

    fn picture_from(&self, area: Rect, allowed: &[Rect]) -> Result<Picture, Failure> {
        self.frozen
            .picture_from(area, allowed)
            .map_err(|e| failure(&e))
    }

    fn window_picture(&self, window: isize) -> Result<Picture, WindowError> {
        grab::window(window).map_err(|error| match error {
            GrabError::Closed | GrabError::NotCapturable => WindowError::Closed,
            _ => {
                tracing::warn!(%error, "a window could not be captured by itself");
                WindowError::Unavailable
            }
        })
    }

    fn raster(&self) -> Box<dyn TextRaster> {
        Box::new(GdiText)
    }
}

/// Tone maps the HDR monitors. `true` when one has to stay as GDI saw it.
fn map_hdr(frozen: &mut Frozen) -> bool {
    let mut washed = false;
    let mapped: Vec<_> = frozen
        .screens()
        .iter()
        .enumerate()
        .filter_map(|(i, screen)| Some((i, screen.hdr.as_ref()?)))
        .map(|(i, hdr)| {
            let picture = hdr.frame.as_ref().and_then(|frame| {
                tone_map(frame.width, frame.height, &frame.data, hdr.sdr_white).ok()
            });
            (i, picture)
        })
        .collect();
    for (screen, picture) in mapped {
        washed |= !picture.is_some_and(|p| frozen.replace(screen, &p));
    }
    washed
}

/// Keeps the newest mouse move while the UI thread is busy.
#[derive(Default)]
struct Latest(Mutex<Option<Event>>);

impl Latest {
    /// True when nothing was waiting, so the UI thread has to be woken.
    fn put(&self, event: Event) -> bool {
        let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        slot.replace(event).is_none()
    }

    fn take(&self) -> Option<Event> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// The closure the overlay thread of one capture reports to.
fn notifier(run: u64, capture: u64, post: Post) -> impl Fn(OverlayEvent) + Send + 'static {
    let latest = Arc::new(Latest::default());
    move |event| {
        let moved = matches!(event, OverlayEvent::Moved { .. });
        let Some(event) = translate(event) else {
            return;
        };
        if moved {
            if latest.put(event) {
                let latest = latest.clone();
                // Fails only once the event loop is gone, when nothing is left to show.
                drop(slint::invoke_from_event_loop(move || {
                    if let Some(event) = latest.take() {
                        post(run, capture, event);
                    }
                }));
            }
        } else {
            drop(slint::invoke_from_event_loop(move || {
                post(run, capture, event)
            }));
        }
    }
}

/// The monitors are still where the pictures were taken.
fn unchanged(monitors: &[Monitor]) -> bool {
    tt_win::monitors::displays().is_ok_and(|now| {
        now.len() == monitors.len()
            && now.iter().zip(monitors).all(|(display, monitor)| {
                let b = display.monitor.bounds;
                let m = monitor.bounds;
                (b.x, b.y) == (m.origin.x, m.origin.y)
                    && (i64::from(b.width), i64::from(b.height))
                        == (i64::from(m.width), i64::from(m.height))
            })
    })
}

impl Env for Live {
    fn freeze(&mut self) -> Result<Box<dyn Desk>, Failure> {
        // Listed before any window of ours appears (capturable windows first, minimised last).
        let windows = grab::all_windows().map_err(|e| failure(&e))?;
        let mut frozen = Frozen::take().map_err(|e| failure(&e))?;
        if map_hdr(&mut frozen) {
            self.context
                .show_notice("Colours may look washed out on this HDR display.");
        }
        let monitors = frozen
            .screens()
            .iter()
            .map(|s| Monitor {
                bounds: s.bounds,
                work: s.work,
                dpi: s.dpi,
            })
            .collect();
        let windows = windows
            .into_iter()
            .map(|w| {
                let title = grab::window_title(w.window);
                WindowInfo {
                    id: w.window,
                    pid: w.pid,
                    bounds: w.bounds,
                    unlisted: w.shell || w.tool_window || title.trim().is_empty(),
                    title,
                    blocked: w.blocks_capture,
                    minimized: w.minimized,
                }
            })
            .collect();
        Ok(Box::new(LiveDesk {
            frozen,
            monitors,
            windows,
        }))
    }

    fn pointer(&self) -> Point {
        tt_win::window_style::cursor_position()
            .map_or_else(|_| Point::default(), |p| Point { x: p.x, y: p.y })
    }

    fn front_window(&mut self, menu: bool) -> Option<WindowInfo> {
        let listed = grab::windows()
            .map_err(|error| tracing::warn!(%error, "the windows were not listed"))
            .unwrap_or_default();
        let front = Target::foreground();
        let class = front.map(|t| t.class_name()).unwrap_or_default();
        let front = front.map(|target| Front {
            window: target.id(),
            class: &class,
            ours: target.pid() == std::process::id(),
            visible: target.is_visible(),
        });
        // the list runs from the front and holds no window of ours
        let behind = || {
            let found = listed.iter().find(|w| {
                !w.tool_window
                    && !grab::window_title(w.window).is_empty()
                    && !Target::from_window(w.window).is_some_and(|t| taskbar(&t.class_name()))
            });
            found.map(|w| w.window)
        };
        let window = pick(front, menu, behind)?;
        let known = listed.iter().find(|w| w.window == window);
        Some(WindowInfo {
            id: window,
            pid: known.map_or(0, |w| w.pid),
            bounds: match known {
                Some(found) => found.bounds,
                None => grab::window_frame(window)?,
            },
            title: String::new(),
            unlisted: false,
            blocked: known.is_some_and(|w| w.blocks_capture),
            minimized: false,
        })
    }

    fn overlay(&mut self, desk: &dyn Desk, capture: u64) -> Result<Box<dyn Overlay>, Failure> {
        let screens = desk
            .monitors()
            .iter()
            .map(|m| {
                Ok(ScreenImage {
                    origin: m.bounds.origin,
                    dpi: m.dpi,
                    picture: desk.picture(m.bounds)?,
                })
            })
            .collect::<Result<Vec<_>, Failure>>()?;
        let appearance = if self.context.appearance().dark {
            Appearance::Dark
        } else {
            Appearance::Light
        };
        let notify = notifier(self.run, capture, self.post);
        let overlay = CaptureOverlay::show(screens, appearance, notify).map_err(|error| {
            tracing::warn!(%error, "no overlay");
            Failure::Overlay
        })?;
        if !unchanged(desk.monitors()) {
            return Err(Failure::Display);
        }
        Ok(Box::new(overlay))
    }

    fn windows(&mut self, capture: u64) -> Box<dyn Windows> {
        let (run, post) = (self.run, self.post);
        // Queued, so that no window is closed from inside its own callback.
        let send = move |event: Event| {
            drop(slint::invoke_from_event_loop(move || {
                post(run, capture, event)
            }));
        };
        Box::new(Chromes::new(
            self.context.appearance(),
            std::rc::Rc::new(send),
        ))
    }

    fn later(&mut self, capture: u64, event: Event) {
        let (run, post) = (self.run, self.post);
        drop(slint::invoke_from_event_loop(move || {
            post(run, capture, event)
        }));
    }

    fn start_later(&mut self, capture: u64) {
        let run = self.run;
        // Queued, so that the windows just closed are destroyed first.
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            if !tt_win::compose::flush(OVERLAY_GONE) {
                tracing::debug!("the compositor did not confirm in time");
            }
            super::deliver_scroll(run, capture, Message::Start);
        });
    }

    fn scroll(&mut self, capture: u64, region: Rect) -> Result<Started, &'static str> {
        super::scrolling::start(self.run, capture, region, &self.monitors())
    }

    fn scroll_view(&mut self, capture: u64) -> Box<dyn ScrollView> {
        let run = self.run;
        // Queued, so that no window is closed from inside its own callback.
        let send = move |message: Message| {
            slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                super::deliver_scroll(run, capture, message);
            });
        };
        let context = self.context.clone();
        Box::new(Panel::new(
            self.context.appearance(),
            std::rc::Rc::new(send),
            std::rc::Rc::new(move |text: &str| context.show_notice(text)),
        ))
    }

    fn monitors(&mut self) -> Vec<Monitor> {
        let displays = tt_win::monitors::displays().unwrap_or_default();
        let rect = |r: tt_win::window_style::Rect| Rect {
            origin: Point { x: r.x, y: r.y },
            width: u32::try_from(r.width).unwrap_or(0),
            height: u32::try_from(r.height).unwrap_or(0),
        };
        displays
            .iter()
            .map(|d| Monitor {
                bounds: rect(d.monitor.bounds),
                work: rect(d.monitor.work),
                dpi: d.monitor.dpi,
            })
            .collect()
    }

    fn now(&self) -> Stamp {
        let time = tt_win::clock::local_time(SystemTime::now());
        time.map_or(
            Stamp {
                year: 1970,
                month: 1,
                day: 1,
                hour: 0,
                minute: 0,
                second: 0,
            },
            |t| Stamp {
                year: t.year,
                month: t.month,
                day: t.day,
                hour: t.hour,
                minute: t.minute,
                second: t.second,
            },
        )
    }

    fn notice(&mut self, text: &str) {
        self.context.show_notice(text);
    }

    fn watch_delay(&mut self, capture: u64) -> Box<dyn Any> {
        let (run, post) = (self.run, self.post);
        let watch = SessionWatch::start(move |_| {
            // Fails only once the event loop is gone, when nothing is left to cancel.
            drop(slint::invoke_from_event_loop(move || {
                post(run, capture, Event::Gone(CloseReason::Locked));
            }));
        });
        if let Err(error) = &watch {
            tracing::warn!(%error, "a lock will not cancel the countdown");
        }
        Box::new(watch.ok())
    }

    fn studio(&mut self) -> Arc<dyn Studio> {
        Arc::new(LiveStudio {
            ledger: self.ledger.clone(),
        })
    }

    fn record_post(&mut self, id: u64) -> session::Post {
        let run = self.run;
        Arc::new(move |message| {
            // Fails only once the event loop is gone, when nothing is left to show.
            drop(slint::invoke_from_event_loop(move || {
                super::deliver_record(run, id, message);
            }));
        })
    }

    fn record_view(&mut self, id: u64) -> Box<dyn RecordView> {
        let context = self.context.clone();
        Box::new(crate::record::windows::Windows::new(
            self.context.appearance(),
            self.record_post(id),
            std::rc::Rc::new(move |text: &str| context.show_notice(text)),
        ))
    }

    fn making_view(&mut self, id: u64) -> Box<dyn MakingView> {
        Box::new(crate::record::making::window::MakingWindows::new(
            self.context.appearance(),
            self.record_post(id),
        ))
    }

    fn capture_temp(&self) -> PathBuf {
        self.context.paths().capture_temp_dir()
    }

    fn scraps(&self) -> Ledger {
        self.scraps.clone()
    }

    fn recordings_folder(&self, setting: &str) -> Option<PathBuf> {
        let environment = tt_core::Environment::from_process();
        capture_folder(CaptureFolder::Recordings, setting, &environment)
            .map_err(|error| tracing::warn!(%error, "no folder for recordings"))
            .ok()
    }

    fn remember(&mut self, choices: Choices) {
        self.context
            .edit_settings(move |settings| choices.store(&mut settings.screen_capture));
    }

    fn open_library(&mut self) {
        let run = self.run;
        // Queued, so that the overlay and chrome windows just closed leave the screen first.
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            if !tt_win::compose::flush(OVERLAY_GONE) {
                tracing::debug!("the compositor did not confirm in time");
            }
            super::deliver_library(run);
        });
    }

    fn open_settings(&mut self) {
        let context = self.context.clone();
        // Queued, so that the overlay and chrome windows just closed leave the screen
        // before the TinyToys window is brought to the front.
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            if !tt_win::compose::flush(OVERLAY_GONE) {
                tracing::debug!("the compositor did not confirm in time");
            }
            context.open_settings(tt_core::ModuleId::ScreenCapture);
        });
    }
}
