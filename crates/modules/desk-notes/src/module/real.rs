//! The real desktop: the windows of the `windows` module and what Windows knows.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::time::{Instant, SystemTime};

use tt_core::convert::LocalTime;
use tt_core::notes::place::{Monitor, Rect};
use tt_core::notes::{NoteColor, TooLarge};
use tt_core::{Appearance, ModuleContext, ModuleId, NoticeAction};
use tt_win::focus::{self, Target};
use tt_win::window_style::cursor_position;

use super::{UNDO_DELETE, dispatch};
use crate::engine::{Desktop, ListSurface, Row, Surface, View};
use crate::windows::{AllNotesWindow, Guard, NoteWindow};

pub(super) struct RealDesktop {
    pub(super) context: ModuleContext,
}

impl RealDesktop {
    /// Contains a panic in a window's own callbacks.
    fn guard(&self) -> Guard {
        let context = self.context.clone();
        Rc::new(move |run: &mut dyn FnMut()| {
            context.guard(run);
        })
    }
}

impl Surface for NoteWindow {
    fn text(&self) -> String {
        NoteWindow::text(self)
    }
    fn set_text(&self, text: &str) {
        NoteWindow::set_text(self, text);
    }
    fn set_color(&self, color: NoteColor) {
        NoteWindow::set_color(self, color);
    }
    fn set_text_size(&self, size: u8) {
        NoteWindow::set_text_size(self, size);
    }
    fn set_pinned(&self, pinned: bool) {
        NoteWindow::set_pinned(self, pinned);
    }
    fn set_rolled(&self, rolled: bool) {
        NoteWindow::set_rolled(self, rolled);
    }
    fn set_not_saved(&self, not_saved: bool) {
        NoteWindow::set_not_saved(self, not_saved);
    }
    fn set_rect(&self, rect: Rect) {
        NoteWindow::set_rect(self, rect);
    }
    fn set_appearance(&self, appearance: &Appearance) {
        NoteWindow::set_appearance(self, appearance);
    }
    fn focus(&self) {
        NoteWindow::focus(self);
    }
    fn insert_text(&self, text: &str) -> Result<(), TooLarge> {
        NoteWindow::insert_text(self, text)
    }
    fn window_id(&self) -> Option<isize> {
        NoteWindow::window_id(self)
    }
}

impl ListSurface for AllNotesWindow {
    fn set_rows(&self, rows: Vec<Row>) {
        AllNotesWindow::set_rows(self, rows);
    }
    fn set_trash(&self, rows: Vec<Row>, days: u32) {
        AllNotesWindow::set_trash(self, rows, days);
    }
    fn set_appearance(&self, appearance: &Appearance) {
        AllNotesWindow::set_appearance(self, appearance);
    }
    fn focus(&self) {
        AllNotesWindow::focus(self);
    }
}

impl Desktop for RealDesktop {
    type Note = NoteWindow;
    type List = AllNotesWindow;

    fn open_note(&self, serial: u64, view: View) -> Result<NoteWindow, String> {
        let appearance = self.context.appearance();
        let guard = self.guard();
        // one note that cannot be shown must not take the others or the app with it
        let opened = catch_unwind(AssertUnwindSafe(move || {
            NoteWindow::open(view, &appearance, guard, move |event| {
                dispatch(|engine| engine.note_event(serial, event));
            })
        }));
        match opened {
            Ok(window) => window.map_err(|error| error.to_string()),
            Err(_) => Err("opening the note panicked".to_owned()),
        }
    }

    fn open_list(&self) -> Result<AllNotesWindow, String> {
        let appearance = self.context.appearance();
        AllNotesWindow::open(&appearance, self.guard(), |event| {
            dispatch(|engine| engine.list_event(event));
        })
        .map_err(|error| error.to_string())
    }

    fn cursor(&self) -> (i32, i32) {
        cursor_position().map_or((0, 0), |point| (point.x, point.y))
    }

    fn monitors(&self) -> Vec<Monitor> {
        let displays = tt_win::monitors::displays().unwrap_or_else(|error| {
            tracing::warn!(%error, "monitors not listed");
            Vec::new()
        });
        displays
            .into_iter()
            .map(|display| {
                let work = display.monitor.work;
                Monitor {
                    id: display.id,
                    work: Rect {
                        x: work.x,
                        y: work.y,
                        width: work.width,
                        height: work.height,
                    },
                    dpi: display.monitor.dpi,
                    primary: display.primary,
                }
            })
            .collect()
    }

    fn now(&self) -> LocalTime {
        tt_win::clock::local_time(SystemTime::now()).unwrap_or(LocalTime {
            year: 1970,
            month: 1,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
        })
    }

    fn instant(&self) -> Instant {
        Instant::now()
    }

    fn foreground(&self) -> Option<isize> {
        Target::foreground().map(|t| t.id())
    }

    fn return_focus(&self, own: Option<isize>, remembered: Option<isize>) {
        let target = remembered
            .and_then(Target::from_window)
            .filter(|t| Some(t.id()) != own && t.is_valid() && t.is_visible())
            .or_else(|| own.and_then(focus::below));
        if !target.is_some_and(|t| t.activate()) {
            tracing::info!("no window to give the keyboard back to");
        }
    }

    fn appearance(&self) -> Appearance {
        self.context.appearance()
    }

    fn notice(&self, text: &str) {
        self.context.show_notice(text);
    }

    fn notice_undo(&self, text: &str) {
        let undo = NoticeAction {
            label: "Undo".to_owned(),
            id: UNDO_DELETE,
        };
        self.context.show_notice_with_action(text, undo);
    }

    fn open_settings(&self) {
        self.context.open_settings(ModuleId::DeskNotes);
    }

    fn status_changed(&self) {
        self.context.refresh_status();
    }
}
