//! The History view through the window, headless, with a made-up history.

use slint::platform::Key;
use slint::{ComponentHandle, Model};
use tt_core::perf::{Demand, DeviceId};
use tt_core::settings::PerformanceTab;

use super::fake::*;
use super::source::HistoryEvent;
use crate::ui::{HistData, HistKey, HistView};
use crate::window::fake::{Options, Rig, devices};

fn rig() -> Rig {
    let rig = Rig::testing_with(Options {
        tab: PerformanceTab::Performance,
        ..Options::default()
    });
    for step in 1..=3 {
        rig.devices(devices(step));
    }
    rig
}

fn data(rig: &Rig) -> HistData<'_> {
    rig.window.ui().global::<HistData<'_>>()
}

fn text(rig: &Rig, id: &str) -> String {
    rig.label(id)
}

fn value(rig: &Rig, id: &str) -> String {
    rig.element(id)
        .accessible_value()
        .unwrap_or_default()
        .to_string()
}

/// Opens History over an hour of records and gives the plots a size, as the layout would.
fn opened(records: Vec<crate::record::Record>) -> (Rig, std::rc::Rc<Fake>) {
    let rig = rig();
    let fake = attach(&rig, records, true);
    rig.press(&[Key::Control], "h");
    fake.answer(&rig);
    data(&rig).invoke_plot_sized(600, 40);
    rig.settle();
    (rig, fake)
}

#[test]
fn ctrl_h_opens_it_from_any_tab_and_adds_no_sampling() {
    let rig = rig();
    let fake = attach(&rig, history(HOUR, &[]), true);
    let before: Demand = rig.last_demand();
    rig.press(&[Key::Control], "h");
    assert_eq!(rig.last_demand(), before);
    assert!(data(&rig).get_view() == HistView::Loading);
    assert!(fake.watched.get());
    fake.answer(&rig);
    assert!(data(&rig).get_view() == HistView::Records);
    assert!(rig.find("hist-charts").is_some());
    assert!(rig.find("perf-interval").is_none());
    assert!(rig.find("perf-pause").is_none());

    let rig = Rig::testing();
    attach(&rig, Vec::new(), false);
    rig.press(&[Key::Control], "h");
    assert!(rig.window.ui().get_tab() == 1);
    assert!(rig.find("hist-entry").is_some());
}

#[test]
fn off_without_data_says_so_and_turns_recording_on() {
    let rig = rig();
    let fake = attach(&rig, Vec::new(), false);
    rig.press(&[Key::Control], "h");
    fake.answer(&rig);
    assert_eq!(text(&rig, "hist-off"), "History is off.");
    assert!(rig.find("hist-charts").is_none());
    rig.click("hist-turn-on");
    assert!(rig.host.settings.borrow().performance.record_history);
}

#[test]
fn recording_without_a_record_says_that_values_come() {
    let rig = rig();
    let fake = attach(&rig, Vec::new(), true);
    rig.press(&[Key::Control], "h");
    fake.answer(&rig);
    assert_eq!(
        text(&rig, "hist-first"),
        "Recording. The first values appear within a minute."
    );
    // the first batch
    *fake.records.borrow_mut() = history(HOUR, &[]);
    rig.window.history_event(HistoryEvent::FilesChanged);
    rig.settle();
    fake.answer(&rig);
    assert!(data(&rig).get_view() == HistView::Records);
}

#[test]
fn off_with_data_shows_the_charts_and_the_note() {
    let rig = rig();
    let fake = attach(&rig, history(HOUR, &[]), false);
    fake.unreadable.set(true);
    fake.save_failed.set(true);
    rig.press(&[Key::Control], "h");
    fake.answer(&rig);
    let shown = data(&rig);
    assert!(shown.get_view() == HistView::Records);
    assert!(shown.get_off_note());
    assert!(shown.get_unreadable());
    assert!(shown.get_save_failed());
    assert!(rig.find("hist-turn-on").is_some());
}

#[test]
fn a_range_without_records_says_so_and_a_gap_has_its_own_words() {
    let old: Vec<_> = history(HOUR, &[])
        .into_iter()
        .map(|mut r| {
            r.time_ms -= 3 * DAY;
            r
        })
        .collect();
    let (rig, _fake) = opened(old);
    assert!(data(&rig).get_empty());
    assert!(rig.find("hist-empty").is_some());
    let (rig, _fake) = opened(history(HOUR, &[(0.4, 0.6)]));
    assert!(!data(&rig).get_empty());
    data(&rig).invoke_pointed(0.5);
    rig.settle();
    assert_eq!(
        text(&rig, "hist-message"),
        "Nothing was recorded at this time."
    );
    assert!(rig.find("hist-table").is_none());
}

#[test]
fn the_keyboard_points_pins_and_unpins() {
    let (rig, _fake) = opened(history(HOUR, &[]));
    assert_eq!(
        text(&rig, "hist-message"),
        "Point at a chart to see what was busy."
    );
    rig.click("hist-charts");
    rig.key(Key::LeftArrow);
    assert_eq!(text(&rig, "hist-time"), "Tue 29 Dec, 14:45:00");
    assert!(value(&rig, "hist-charts").starts_with("Tue 29 Dec, 14:45:00, CPU "));
    rig.key(Key::LeftArrow);
    assert_eq!(text(&rig, "hist-time"), "Tue 29 Dec, 14:44:50");
    assert!(rig.find("hist-table").is_some());
    rig.key(Key::Return);
    assert!(data(&rig).get_pinned());
    data(&rig).invoke_pointed(0.1);
    rig.settle();
    assert_eq!(text(&rig, "hist-time"), "Tue 29 Dec, 14:44:50");
    rig.key(Key::Escape);
    assert!(!data(&rig).get_pinned());
    assert!(rig.find("hist-time").is_none());
}

#[test]
fn zoom_page_and_the_presets_change_the_range() {
    let (rig, fake) = opened(history(2 * DAY, &[]));
    assert_eq!(data(&rig).get_preset(), 0);
    data(&rig).invoke_key(HistKey::ZoomIn);
    rig.settle();
    assert_eq!(data(&rig).get_preset(), -1);
    rig.click("hist-range-24h");
    fake.answer(&rig);
    assert_eq!(data(&rig).get_preset(), 2);
    data(&rig).invoke_key(HistKey::PageUp);
    fake.answer(&rig);
    let axis = data(&rig).get_axis();
    assert_eq!(axis.row_data(4).unwrap_or_default(), "02:45");
    rig.click("hist-now");
    fake.answer(&rig);
    let axis = data(&rig).get_axis();
    assert_eq!(axis.row_data(4).unwrap_or_default(), "14:45");
    data(&rig).invoke_key(HistKey::Home);
    fake.answer(&rig);
    let axis = data(&rig).get_axis();
    assert_eq!(axis.row_data(0).unwrap_or_default(), "14:45");
}

#[test]
fn only_the_range_shown_is_read() {
    let (_rig, fake) = opened(history(3 * DAY, &[]));
    let loads = fake.loads.borrow();
    assert!(
        loads.iter().all(|(from, to)| to - from < 2 * HOUR),
        "{loads:?}"
    );
}

#[test]
fn the_high_buttons_pin_the_peak_and_say_when_there_is_none() {
    let (rig, fake) = opened(history(DAY, &[]));
    rig.click("hist-prev");
    fake.answer(&rig);
    assert!(data(&rig).get_pinned());
    assert!(data(&rig).get_high_cpu());
    let first = text(&rig, "hist-time");
    // full memory came before the busy processor
    rig.click("hist-prev");
    fake.answer(&rig);
    assert!(data(&rig).get_high_memory());
    assert_ne!(text(&rig, "hist-time"), first);
    rig.click("hist-next");
    fake.answer(&rig);
    assert_eq!(text(&rig, "hist-time"), first);
    rig.click("hist-next");
    fake.answer(&rig);
    assert_eq!(rig.window.ui().get_toast(), "No later high was found.");
}

#[test]
fn clear_asks_first_and_cancel_keeps_the_history() {
    let (rig, fake) = opened(history(HOUR, &[]));
    rig.click("hist-clear");
    assert!(rig.find("dlg-cancel").is_some());
    // the dialog keeps the window's keys
    rig.press(&[Key::Control], "1");
    assert_eq!(rig.window.ui().get_tab(), 1);
    rig.key(Key::Return);
    assert!(rig.find("dlg-cancel").is_none());
    assert_eq!(fake.cleared.get(), 0);
    rig.click("hist-clear");
    rig.click("dlg-confirm");
    assert_eq!(fake.cleared.get(), 1);
    rig.window.history_event(HistoryEvent::Cleared(true));
    rig.settle();
    fake.answer(&rig);
    assert_eq!(rig.window.ui().get_toast(), "History cleared");
    assert!(data(&rig).get_view() == HistView::First);
}

#[test]
fn the_entry_is_the_last_of_the_device_list() {
    let rig = rig();
    let fake = attach(&rig, history(HOUR, &[]), true);
    rig.key(Key::End);
    fake.answer(&rig);
    assert!(data(&rig).get_shown());
    rig.key(Key::UpArrow);
    assert!(!data(&rig).get_shown());
    assert_eq!(rig.label("perf-title"), "Battery");
    rig.key(Key::DownArrow);
    assert!(data(&rig).get_shown());
    rig.key(Key::Home);
    assert_eq!(rig.label("perf-title"), "CPU");
    rig.click("hist-entry");
    rig.click("perf-device-cpu");
    assert!(!data(&rig).get_shown());
    assert_eq!(rig.last_demand().device_details, Some(DeviceId::Cpu));
}

#[test]
fn leaving_the_tab_lets_the_records_and_the_listener_go() {
    let (rig, fake) = opened(history(HOUR, &[]));
    rig.press(&[Key::Control], "1");
    assert!(!fake.watched.get());
    assert_eq!(data(&rig).get_rows().row_count(), 0);
    assert_eq!(data(&rig).get_busy().row_count(), 0);
    // nothing is read while it is not seen
    fake.loads.borrow_mut().clear();
    rig.window.history_event(HistoryEvent::FilesChanged);
    rig.settle();
    assert!(fake.loads.borrow().is_empty());
    rig.press(&[Key::Control], "2");
    assert!(fake.watched.get());
    assert_eq!(fake.loads.borrow().len(), 1);
}

#[test]
fn a_minimized_window_reads_when_it_is_back() {
    let (rig, fake) = opened(history(HOUR, &[]));
    rig.window.minimized(true);
    fake.loads.borrow_mut().clear();
    rig.window.history_event(HistoryEvent::FilesChanged);
    rig.settle();
    assert!(fake.loads.borrow().is_empty());
    rig.window.minimized(false);
    assert_eq!(fake.loads.borrow().len(), 1);
}

/// Seven days are too many to keep every process list.
#[test]
fn a_long_range_reads_the_moment_when_asked() {
    let (rig, fake) = opened(history(7 * DAY, &[]));
    rig.click("hist-range-7d");
    fake.answer(&rig);
    let asked = fake.peeked.borrow().len();
    rig.click("hist-charts");
    rig.key(Key::LeftArrow);
    rig.settle();
    assert!(rig.find("hist-busy-loading").is_some());
    assert_eq!(data(&rig).get_busy().row_count(), 0);
    // newest wins: nothing more is asked while a question is out
    rig.key(Key::LeftArrow);
    rig.key(Key::LeftArrow);
    assert_eq!(fake.moments.borrow().len(), 1);
    assert_eq!(fake.peeked.borrow().len(), asked + 1);
    fake.answer_moment(&rig);
    assert_eq!(fake.peeked.borrow().len(), asked + 2);
    assert!(rig.find("hist-busy-loading").is_some());
    fake.answer_moment(&rig);
    assert!(rig.find("hist-busy-loading").is_none());
    assert!(data(&rig).get_busy().row_count() > 0);
    assert!(fake.moments.borrow().is_empty());
}
