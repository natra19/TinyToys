use i_slint_backend_testing::{ElementHandle, ElementQuery};
use slint::ComponentHandle;

use super::*;
use crate::controller::tests::setup_with;
use crate::registry::tests::Fault;
use crate::ui::MainWindow;
use crate::view::View;

struct WindowOpener(MainWindow);

impl PageOpener for WindowOpener {
    fn open_page(&self, page: Page) {
        self.0.set_page(page.index());
    }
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

#[test]
fn each_hotkey_opens_the_switcher_its_way() {
    assert_eq!(open_of(Press::Forward), Open::Forward);
    assert_eq!(open_of(Press::Back), Open::Backward);
    assert_eq!(open_of(Press::Pin), Open::Pinned);
}

#[test]
fn the_popups_window_is_taken_over_once_and_only_while_it_was_open() {
    let origin = PopupOrigin::default();
    assert_eq!(origin.taken(false), None);

    origin.opening(Some(7));
    assert_eq!(origin.taken(true), Some(7));
    assert_eq!(origin.taken(true), None);

    // closed by itself before the switcher came
    origin.opening(Some(7));
    assert_eq!(origin.taken(false), None);

    origin.opening(Some(7));
    origin.opening(Some(9));
    assert_eq!(origin.taken(true), Some(9));
}

#[test]
fn settings_button_lands_on_quick_switch_page() {
    i_slint_backend_testing::init_no_event_loop();
    let mut setup = setup_with(Fault::None, &[]);
    let window = MainWindow::new().expect("window");
    let _view = View::new(&window, &mut setup.controller);
    window.show().expect("show");
    window
        .window()
        .set_size(slint::LogicalSize::new(960.0, 720.0));

    let host = SwitcherHost {
        app: Weak::new(),
        pages: WindowOpener(window.clone_strong()),
    };

    window.set_page(Page::Overview.index());
    host.open_settings();
    assert_eq!(window.get_page(), Page::QuickSwitch.index());
    assert_eq!(
        get(&window, "nav-quick-switch").accessible_item_selected(),
        Some(true)
    );
    assert!(find(&window, "switcher-enabled").is_some());
}
