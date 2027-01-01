use std::rc::Weak;

use i_slint_backend_testing::{ElementHandle, ElementQuery};
use quick_access::Host;
use slint::ComponentHandle;
use tt_core::ModuleId;

use super::{PageOpener, PopupHost};
use crate::controller::tests::setup_with;
use crate::pages::Page;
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
fn gear_lands_on_quick_access_and_rail_open_lands_on_overview() {
    i_slint_backend_testing::init_no_event_loop();
    let mut setup = setup_with(Fault::None, &[]);
    let window = MainWindow::new().expect("window");
    let _view = View::new(&window, &mut setup.controller);
    window.show().expect("show");
    window
        .window()
        .set_size(slint::LogicalSize::new(960.0, 720.0));

    let host = PopupHost {
        app: Weak::new(),
        pages: WindowOpener(window.clone_strong()),
    };

    // Start on another page; the gear opens Quick Access settings.
    window.set_page(Page::About.index());
    host.open_settings();
    assert_eq!(window.get_page(), Page::QuickAccess.index());
    assert_eq!(
        get(&window, "nav-quick-access").accessible_item_selected(),
        Some(true)
    );
    assert!(find(&window, "quick-access-enabled").is_some());

    // The rail's Open TinyToys button opens the Overview.
    host.open_app_window();
    assert_eq!(window.get_page(), Page::Overview.index());
    assert_eq!(
        get(&window, "nav-overview").accessible_item_selected(),
        Some(true)
    );

    // Tool actions still open their own tool's page.
    host.open_tool_page(ModuleId::Converter);
    assert_eq!(window.get_page(), Page::Tool(ModuleId::Converter).index());
    assert_eq!(
        get(&window, "nav-converter").accessible_item_selected(),
        Some(true)
    );
}
