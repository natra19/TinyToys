//! The page, headless, driven by accessible id.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::{ElementHandle, ElementQuery};

use super::*;

#[test]
fn a_name_gets_its_extension_and_is_listed_once() {
    let listed = ["Taskmgr.exe".to_owned()];
    assert_eq!(excluded_name(" game ", &listed), Ok("game.exe".to_owned()));
    assert_eq!(excluded_name("A.EXE", &listed), Ok("A.EXE".to_owned()));
    assert_eq!(excluded_name("taskmgr", &listed), Err(DUPLICATE));
    assert_eq!(excluded_name("  ", &listed), Err(EMPTY_NAME));
    assert_eq!(excluded_name(".EXE", &listed), Err(EMPTY_NAME));
    for path in ["C:\\a.exe", "dir/a.exe", "c:a", "game*.exe", "a?|b"] {
        assert_eq!(excluded_name(path, &listed), Err(NOT_A_NAME), "{path}");
    }
}

#[test]
fn the_color_tab_follows_the_setting() {
    let blue = custom_color("#2f6feb").expect("color");
    assert_eq!(color_choice(blue, false), (CUSTOM, "#2F6FEB".to_owned()));
    assert_eq!(color_choice(BorderColor::Accent, false).0, 1);
    assert_eq!(color_choice(BorderColor::Tool, true).0, CUSTOM);
    assert_eq!(custom_color("accent"), None);
    assert_eq!(custom_color("#12"), None);
    assert_eq!((thickness(0), thickness(99)), (1, 8));
}

fn find(window: &MainWindow, id: &str) -> Option<ElementHandle> {
    let wanted = id.to_owned();
    ElementQuery::from_root(window)
        .match_predicate(move |e| e.accessible_id().is_some_and(|i| i == wanted.as_str()))
        .find_first()
}

fn get(window: &MainWindow, id: &str) -> ElementHandle {
    find(window, id).unwrap_or_else(|| panic!("no element with accessible-id {id}"))
}

fn open() -> MainWindow {
    i_slint_backend_testing::init_no_event_loop();
    let window = MainWindow::new().expect("window");
    let mut tools: Vec<crate::ui::ToolState> = vec![Default::default(); 5];
    tools[4].on = true;
    window
        .global::<crate::ui::AppState>()
        .set_tools(ModelRc::new(VecModel::from(tools)));
    window.show().expect("show");
    window
        .window()
        .set_size(slint::LogicalSize::new(960.0, 2000.0));
    window.set_page(5);
    window
}

fn pinned(titles: &[&str]) -> ModelRc<PinnedItem> {
    let items: Vec<PinnedItem> = titles
        .iter()
        .enumerate()
        .map(|(at, title)| PinnedItem {
            id: (at + 7).to_string().into(),
            app: "editor".into(),
            title: (*title).into(),
        })
        .collect();
    ModelRc::new(VecModel::from(items))
}

#[test]
fn an_empty_list_has_no_unpin_buttons() {
    let window = open();
    get(&window, "pinned-list");
    assert!(find(&window, "unpin-all").is_none());
    assert!(find(&window, "unpin-0").is_none());
}

#[test]
fn the_list_buttons_ask_rust() {
    let window = open();
    let state = window.global::<AlwaysOnTopState>();
    state.set_pinned(pinned(&["one", "two"]));
    let log = Rc::new(RefCell::new(Vec::new()));
    let seen = log.clone();
    state.on_unpin(move |at| seen.borrow_mut().push(format!("unpin {at}")));
    let seen = log.clone();
    state.on_unpin_all(move || seen.borrow_mut().push("all".to_owned()));
    get(&window, "unpin-1").invoke_accessible_default_action();
    get(&window, "unpin-all").invoke_accessible_default_action();
    assert_eq!(*log.borrow(), ["unpin 1", "all"]);
}

#[test]
fn every_setting_is_there_and_custom_color_shows_its_field() {
    let window = open();
    let state = window.global::<AlwaysOnTopState>();
    state.set_show_border(true);
    state.set_excluded(ModelRc::new(VecModel::from(vec!["Taskmgr.exe".into()])));
    for id in [
        "switch-show-border",
        "border-color",
        "border-color-tool",
        "border-color-accent",
        "border-color-custom",
        "border-thickness",
        "switch-pin-sound",
        "excluded-app-name",
        "add-excluded-app",
        "remove-excluded-0",
    ] {
        get(&window, id);
    }
    assert!(find(&window, "custom-border-color").is_none());
    state.set_color(CUSTOM);
    get(&window, "custom-border-color");
}

#[test]
fn adding_sends_the_typed_name() {
    let window = open();
    let state = window.global::<AlwaysOnTopState>();
    let asked = Rc::new(RefCell::new(String::new()));
    let seen = asked.clone();
    state.on_add_excluded(move |name| *seen.borrow_mut() = name.into());
    get(&window, "excluded-app-name").set_accessible_value("game");
    get(&window, "add-excluded-app").invoke_accessible_default_action();
    assert_eq!(*asked.borrow(), "game");
}

#[test]
fn rows_are_updated_in_place() {
    let model: ModelRc<SharedString> = ModelRc::new(VecModel::default());
    update(&model, vec!["a".into(), "b".into()]);
    update(&model, vec!["b".into()]);
    assert_eq!(model.iter().collect::<Vec<_>>(), ["b"]);
}

#[test]
fn unpin_takes_the_window_of_the_row_on_screen() {
    let window = open();
    window
        .global::<AlwaysOnTopState>()
        .set_pinned(pinned(&["one", "two"]));
    let asked = Rc::new(RefCell::new(Vec::new()));
    let seen = asked.clone();
    wire_unpin(&window, move |id| seen.borrow_mut().push(id));
    get(&window, "unpin-1").invoke_accessible_default_action();
    assert_eq!(*asked.borrow(), [8]);
}

#[test]
fn a_reset_leaves_the_custom_tab() {
    let window = open();
    let state = window.global::<AlwaysOnTopState>();
    let pins = always_on_top::Shared::default();
    let mut settings = Settings::default();
    state.set_custom_chosen(true);
    refresh(&window, &settings, &pins);
    settings.always_on_top.border_color = custom_color("#FF0000").expect("color");
    state.set_custom_chosen(true);
    refresh(&window, &settings, &pins);
    assert_eq!(state.get_color(), CUSTOM);
    refresh(&window, &Settings::default(), &pins);
    assert_eq!(state.get_color(), 0);
}
