//! The page, headless, driven by accessible id.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::{ElementHandle, ElementQuery, mock_elapsed_time};

use super::*;

fn find(window: &MainWindow, id: &str) -> Option<ElementHandle> {
    let wanted = id.to_owned();
    ElementQuery::from_root(window)
        .match_predicate(move |e| e.accessible_id().is_some_and(|i| i == wanted.as_str()))
        .find_first()
}

fn get(window: &MainWindow, id: &str) -> ElementHandle {
    find(window, id).unwrap_or_else(|| panic!("no element with accessible-id {id}"))
}

fn open(on: bool, settings: &Settings, history: &str) -> MainWindow {
    i_slint_backend_testing::init_no_event_loop();
    let window = MainWindow::new().expect("window");
    let mut tools: Vec<crate::ui::ToolState> = vec![Default::default(); 3];
    tools[1].on = on;
    window
        .global::<crate::ui::AppState>()
        .set_tools(ModelRc::new(VecModel::from(tools)));
    window.show().expect("show");
    window
        .window()
        .set_size(slint::LogicalSize::new(960.0, 2000.0));
    window.set_page(2);
    window
        .global::<ColorPickerState>()
        .set_recent(ModelRc::new(VecModel::<RecentColor>::default()));
    show(&window, settings, history);
    window
}

/// Redraws the page from `settings` and a history file with this text.
fn show(window: &MainWindow, settings: &Settings, history: &str) {
    let folder = tempfile::tempdir().expect("temporary folder");
    let file = folder.path().join("colors.toml");
    std::fs::write(&file, history).expect("written");
    refresh(window, settings, &color_picker::Shared::load(file));
}

const TWO: &str = "colors = [\"#1F8A4C\", \"#2F6FEB\"]";

#[test]
fn samples_show_the_last_color_in_every_format() {
    let mut settings = Settings::default();
    settings.color_picker.format = ColorFormat::Hsl;
    settings.color_picker.after_pick = AfterPick::Details;
    let window = open(true, &settings, TWO);
    let state = window.global::<ColorPickerState>();
    assert_eq!(state.get_sample_hex(), "#1F8A4C");
    assert_eq!(state.get_sample_rgb(), "rgb(31, 138, 76)");
    assert_eq!((state.get_format(), state.get_after_pick()), (2, 1));
    assert_eq!(state.get_history_size(), 12);
    assert_eq!(get(&window, "format-hsl").accessible_checked(), Some(true));
    show(&window, &settings, "");
    assert_eq!(state.get_sample_hex(), "#2F6FEB");
    assert!(find(&window, "recent-0").is_none());
}

#[test]
fn an_empty_history_has_no_color_buttons() {
    let window = open(true, &Settings::default(), "");
    get(&window, "pick-color");
    get(&window, "history-size");
    assert!(find(&window, "recent-0").is_none());
    assert!(find(&window, "clear-recent").is_none());
}

#[test]
fn every_control_asks_rust_and_names_itself() {
    let window = open(true, &Settings::default(), TWO);
    let state = window.global::<ColorPickerState>();
    let log = Rc::new(RefCell::new(Vec::new()));
    let seen = log.clone();
    state.on_pick(move || seen.borrow_mut().push("pick".to_owned()));
    let seen = log.clone();
    state.on_copy_recent(move |at| seen.borrow_mut().push(format!("copy {at}")));
    let seen = log.clone();
    state.on_remove_recent(move |at| seen.borrow_mut().push(format!("remove {at}")));
    let seen = log.clone();
    state.on_clear_recent(move || seen.borrow_mut().push("clear".to_owned()));
    let seen = log.clone();
    state.on_choose_format(move |at| seen.borrow_mut().push(format!("format {at}")));
    let seen = log.clone();
    state.on_choose_after_pick(move |at| seen.borrow_mut().push(format!("after {at}")));
    for (id, label) in [
        ("pick-color", "Pick a color"),
        ("recent-1", "Copy #2F6FEB"),
        ("remove-recent-0", "Remove #1F8A4C"),
        ("clear-recent", "Clear all recent colors"),
        ("format-oklch", "OKLCH"),
        ("after-pick-details", "Show color details"),
    ] {
        let element = get(&window, id);
        assert_eq!(element.accessible_label().as_deref(), Some(label), "{id}");
        element.invoke_accessible_default_action();
        mock_elapsed_time(std::time::Duration::from_millis(20));
    }
    assert_eq!(
        *log.borrow(),
        ["pick", "copy 1", "remove 0", "clear", "format 3", "after 1"]
    );
}

#[test]
fn an_off_tool_shows_its_colors_disabled() {
    let window = open(false, &Settings::default(), TWO);
    for id in [
        "pick-color",
        "recent-0",
        "remove-recent-0",
        "clear-recent",
        "format-hex",
    ] {
        assert_eq!(get(&window, id).accessible_enabled(), Some(false), "{id}");
    }
}

#[test]
fn the_history_size_stays_in_range() {
    assert_eq!(
        (history_size(-3), history_size(20), history_size(900)),
        (0, 20, 48)
    );
}
