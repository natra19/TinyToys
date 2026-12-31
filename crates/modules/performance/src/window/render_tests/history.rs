//! Pictures of the History view.

use slint::ComponentHandle;
use slint::platform::Key;
use tt_core::settings::PerformanceTab;

use super::Screen;
use crate::record::Record;
use crate::ui::{HistData, HistView};
use crate::window::history::fake::*;

struct Shown {
    screen: Screen,
    fake: std::rc::Rc<Fake>,
}

fn open(theme: &'static str, records: Vec<Record>, recording: bool) -> Shown {
    let screen = Screen::new(theme, PerformanceTab::Performance);
    screen.samples(30);
    let fake = attach(&screen.rig, records, recording);
    screen.key(&[Key::Control], "h");
    Shown { screen, fake }
}

impl Shown {
    fn data(&self) -> HistData<'_> {
        self.screen.rig.window.ui().global::<HistData<'_>>()
    }

    /// Draws at both sizes; the plots report their sizes while drawing.
    fn both(&self, name: &str) {
        for (name, width, height) in [
            (format!("{name}-wide"), 1600, 900),
            (format!("{name}-min"), 720, 480),
            (name.into(), 960, 640),
        ] {
            self.screen.draw(&name, width, height, 1.0);
            self.fake.answer(&self.screen.rig);
            self.screen.draw(&name, width, height, 1.0);
        }
    }

    fn range(&self, id: &str) {
        self.screen.click(id);
        self.fake.answer(&self.screen.rig);
    }
}

fn history_states(theme: &'static str) {
    let shown = open(theme, Vec::new(), false);
    shown.fake.answer(&shown.screen.rig);
    shown.both("hist-off");
    assert!(shown.data().get_view() == HistView::Off);
}

fn history_first(theme: &'static str) {
    let shown = open(theme, Vec::new(), true);
    shown.both("hist-first");
    assert!(shown.data().get_view() == HistView::First);
}

fn history_hour(theme: &'static str) {
    let shown = open(theme, history(HOUR + HOUR / 2, &[]), true);
    shown.screen.draw("hist-loading", 960, 640, 1.0);
    shown.both("hist-1h");
    assert!(shown.data().get_view() == HistView::Records);
    shown.screen.click("hist-clear");
    shown.both("hist-clear");
}

fn history_gaps(theme: &'static str) {
    let gaps = [(0.13, 0.2), (0.34, 0.43), (0.58, 0.64), (0.82, 0.88)];
    let shown = open(theme, history(DAY, &gaps), true);
    shown.both("hist-24h-fresh");
    shown.range("hist-range-24h");
    shown.both("hist-24h-gaps");
    shown.data().invoke_pointed(0.39);
    shown.screen.settle();
    shown.both("hist-gap");
}

fn history_week(theme: &'static str) {
    let gaps = [(0.2, 0.26), (0.5, 0.57)];
    let shown = open(theme, history(7 * DAY, &gaps), true);
    shown.both("hist-7d-fresh");
    shown.range("hist-range-7d");
    shown.both("hist-7d");
    shown.screen.click("hist-prev");
    shown.fake.answer(&shown.screen.rig);
    shown.both("hist-peak");
    shown.screen.draw("hist-peak-150", 960, 640, 1.5);
    shown.fake.answer(&shown.screen.rig);
    shown.screen.draw("hist-peak-150", 960, 640, 1.5);
    shown.screen.draw("hist-peak", 960, 640, 1.0);
    shown.fake.answer(&shown.screen.rig);
    assert!(shown.data().get_pinned());
}

fn history_notes(theme: &'static str) {
    let shown = open(theme, history(HOUR, &[]), true);
    shown.fake.save_failed.set(true);
    shown.both("hist-save-fail");
    shown.fake.save_failed.set(false);
    shown.fake.unreadable.set(true);
    shown.fake.recording.set(false);
    shown
        .screen
        .rig
        .window
        .history_event(crate::window::history::source::HistoryEvent::FilesChanged);
    shown.fake.answer(&shown.screen.rig);
    shown.both("hist-off-data");
}

fn history_empty(theme: &'static str) {
    let mut old = history(HOUR, &[]);
    for record in &mut old {
        record.time_ms -= 3 * DAY;
    }
    let shown = open(theme, old, true);
    shown.both("hist-empty");
}

renders! {
    history_off_light => history_states("light");
    history_off_dark => history_states("dark");
    history_first_light => history_first("light");
    history_first_dark => history_first("dark");
    history_hour_light => history_hour("light");
    history_hour_dark => history_hour("dark");
    history_gaps_light => history_gaps("light");
    history_gaps_dark => history_gaps("dark");
    history_week_light => history_week("light");
    history_week_dark => history_week("dark");
    history_week_contrast => history_week("contrast");
    history_notes_light => history_notes("light");
    history_notes_dark => history_notes("dark");
    history_empty_light => history_empty("light");
    history_empty_dark => history_empty("dark");
}
