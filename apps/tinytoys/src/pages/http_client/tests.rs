use std::cell::RefCell;

use i_slint_backend_testing::{ElementHandle, ElementQuery};
use slint::platform::WindowEvent;

use super::*;
use crate::controller::tests::setup_with;
use crate::registry::tests::Fault;
use crate::view::View;

#[test]
fn the_page_shows_the_settings_and_asks_for_changes() {
    i_slint_backend_testing::init_no_event_loop();
    let window = MainWindow::new().expect("window");
    let saved = Rc::new(RefCell::new(HttpClient::default()));
    let target = saved.clone();
    wire_choices(&window, move |change| change(&mut target.borrow_mut()));
    let state = window.global::<HttpClientState>();

    state.invoke_set_timeout(99_999);
    state.invoke_set_history_entries(1);
    state.invoke_set_follow_redirects(false);
    state.invoke_choose_proxy(2);
    state.invoke_choose_proxy(9);
    state.invoke_set_proxy_address("proxy.test:8080".into());
    state.invoke_set_history(false);
    state.invoke_set_history_bodies(true);
    state.invoke_folder_chosen(r"D:\Requests".into());
    let stored = saved.borrow().clone();
    assert_eq!((stored.timeout_seconds, stored.history_entries), (3600, 50));
    assert!(!stored.follow_redirects && !stored.history && stored.history_bodies);
    assert_eq!(stored.proxy, ProxyMode::Manual);
    assert_eq!(stored.proxy_address, "proxy.test:8080");
    assert_eq!(stored.collections_folder, r"D:\Requests");

    for refused in [
        "me:pw@proxy.test:8080",
        "proxy.test",
        "https://proxy.test:8080",
    ] {
        state.invoke_set_proxy_address(refused.into());
        assert_eq!(state.get_proxy_error(), BAD_PROXY, "{refused}");
        assert_eq!(saved.borrow().proxy_address, "proxy.test:8080");
    }
    state.invoke_set_proxy_address(" http://[::1]:3128 ".into());
    assert_eq!(state.get_proxy_error(), "");
    assert_eq!(saved.borrow().proxy_address, "http://[::1]:3128");

    let mut settings = Settings::default();
    refresh(&window, &settings);
    assert_eq!(state.get_collections_folder(), COLLECTIONS);
    settings.http_client = stored;
    refresh(&window, &settings);
    assert_eq!(state.get_collections_folder(), r"D:\Requests");
    assert_eq!((state.get_timeout(), state.get_proxy()), (3600, 2));
}

fn find(window: &MainWindow, id: &str) -> Option<ElementHandle> {
    let wanted = id.to_owned();
    ElementQuery::from_root(window)
        .match_predicate(move |e| e.accessible_id().is_some_and(|i| i == wanted.as_str()))
        .find_first()
}

fn press(window: &MainWindow, id: &str) {
    find(window, id)
        .unwrap_or_else(|| panic!("no element {id}"))
        .invoke_accessible_default_action();
}

fn enter(window: &MainWindow) {
    for pressed in [true, false] {
        let text = slint::platform::Key::Return.into();
        window.window().dispatch_event(if pressed {
            WindowEvent::KeyPressed { text }
        } else {
            WindowEvent::KeyReleased { text }
        });
    }
}

#[test]
fn forgetting_asks_first_with_the_focus_on_cancel() {
    i_slint_backend_testing::init_no_event_loop();
    let window = MainWindow::new().expect("window");
    let mut setup = setup_with(Fault::None, &[]);
    let _view = View::new(&window, &mut setup.controller);
    let ran = Rc::new(RefCell::new(Vec::new()));
    let log = ran.clone();
    wire_forget(&window, move |action| log.borrow_mut().push(action));
    window.set_page(10);
    window.show().expect("show");
    // what is scrolled out of sight cannot be found
    window
        .window()
        .set_size(slint::PhysicalSize::new(960, 2400));

    for (button, action) in [
        ("set-http-forget-secrets", http_client::FORGET_SECRETS),
        ("set-http-forget-allowed", http_client::FORGET_ALLOWED),
        (
            "set-http-forget-certificates",
            http_client::FORGET_CERTIFICATE_EXCEPTIONS,
        ),
    ] {
        press(&window, button);
        assert!(
            find(&window, "dlg-title").is_some(),
            "{button}: no question"
        );
        // Enter acts on the focused button: it must be the safe one
        enter(&window);
        assert!(
            find(&window, "dlg-title").is_none(),
            "{button}: still asking"
        );
        assert!(ran.borrow().is_empty(), "{button}: Enter forgot something");

        // the focus is back on the button, so Enter asks again
        enter(&window);
        assert!(find(&window, "dlg-title").is_some(), "{button}: focus lost");
        press(&window, "dlg-confirm");
        assert!(find(&window, "dlg-title").is_none());
        assert_eq!(ran.borrow_mut().pop(), Some(action));
        assert!(ran.borrow().is_empty());
    }
}
