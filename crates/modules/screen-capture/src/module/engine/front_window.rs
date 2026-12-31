//! `Capture active window`: the window in front, taken at once without the overlay.

use super::{Engine, Env, notice_of};
use crate::flow::{Failure, LastRegion, Monitor, WindowError, WindowInfo};
use crate::output::Finish;
use crate::shot::{Place, Shot};
use tt_core::capture::Rect;

const NO_WINDOW: &str = "Click a window first, then capture it.";
const WINDOW_CLOSED: &str = "That window has closed.";
const BLOCKED: &str = "This window blocks capture. It appears black in screenshots and recordings.";

impl<E: Env> Engine<E> {
    /// The window in front as the overlay's `Window` mode takes it, copied at once.
    pub(crate) fn capture_window(&mut self, menu: bool) {
        if self.busy() {
            return;
        }
        let Some(window) = self.env.front_window(menu) else {
            self.env.notice(NO_WINDOW);
            return;
        };
        match self.shot_of_window(&window) {
            Ok(Some(shot)) => {
                self.last_region = shot.at.map(LastRegion::plain);
                self.output.finish(shot, Finish::Copy);
                if window.blocked {
                    self.env.notice(BLOCKED);
                }
            }
            Ok(None) => self.env.notice(WINDOW_CLOSED),
            Err(failure) => self.env.notice(notice_of(failure)),
        }
    }

    /// `None` when the window has gone.
    fn shot_of_window(&mut self, window: &WindowInfo) -> Result<Option<Shot>, Failure> {
        let desk = self.env.freeze()?;
        let on_screen = |m: &&Monitor| {
            let part = window.bounds.intersect(m.bounds);
            part.map_or(0, |p| u64::from(p.width) * u64::from(p.height))
        };
        let Some(monitor) = desk.monitors().iter().max_by_key(on_screen).copied() else {
            return Ok(None);
        };
        let (picture, rect) = match desk.window_picture(window.id) {
            Ok(picture) => {
                let rect = Rect {
                    origin: window.bounds.origin,
                    width: picture.width(),
                    height: picture.height(),
                };
                (picture, rect)
            }
            Err(WindowError::Closed) => return Ok(None),
            Err(WindowError::Unavailable) => {
                let all = desk
                    .monitors()
                    .iter()
                    .fold(Rect::default(), |all, m| all.union(m.bounds));
                let Some(rect) = window.bounds.intersect(all) else {
                    return Ok(None);
                };
                (desk.picture(rect)?, rect)
            }
        };
        let place = Place {
            work: monitor.work,
            dpi: monitor.dpi,
        };
        let shot = Shot::new(picture, self.env.now(), place).ok_or(Failure::Memory)?;
        Ok(Some(Shot {
            at: Some(rect),
            ..shot
        }))
    }
}
