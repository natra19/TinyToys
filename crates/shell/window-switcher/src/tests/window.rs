//! Ids and accessible names, as UI Automation gets them.

use i_slint_backend_testing::{ElementHandle, ElementQuery};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};
use tt_core::switcher::{Mode, Open};

use super::fake::{Harness, four, snapshot};

/// `(id, name, selected)` of every element that has an id.
fn elements(h: &Harness) -> Vec<(String, String, Option<bool>)> {
    let ui = h.opening().ui.clone_strong();
    ElementQuery::from_root(&ui)
        .find_all()
        .into_iter()
        .filter_map(|element| {
            let id = element.accessible_id().filter(|id| id.starts_with("sw-"))?;
            let name = element.accessible_label().unwrap_or_default();
            Some((id.into(), name.into(), element.accessible_item_selected()))
        })
        .collect()
}

fn named(found: &[(String, String, Option<bool>)], id: &str) -> Option<(String, Option<bool>)> {
    let one = found.iter().find(|e| e.0 == id)?;
    Some((one.1.clone(), one.2))
}

#[test]
fn the_window_and_its_rows_carry_the_specs_ids_and_names() {
    let mut windows = snapshot(&[
        (1, "Editor", "main.rs - Editor"),
        (2, "Browser", "Plan"),
        (3, "Editor", "hosts"),
    ]);
    windows.windows[2].minimized = true;
    windows.windows[2].elevated = true;
    let h = Harness::new(windows);
    h.press(Open::Pinned);
    h.ready();
    let found = elements(&h);
    let name = |id: &str| named(&found, id).map(|e| e.0);
    assert_eq!(name("sw-window").as_deref(), Some("Quick Switch"));
    assert_eq!(name("sw-search").as_deref(), Some("Search windows"));
    assert_eq!(name("sw-list").as_deref(), Some("Open windows"));
    assert_eq!(name("sw-app-0").as_deref(), Some("Editor"));
    assert_eq!(name("sw-app-1").as_deref(), Some("Browser"));
    assert_eq!(
        name("sw-item-0").as_deref(),
        Some("main.rs - Editor, Editor")
    );
    assert_eq!(
        name("sw-item-1").as_deref(),
        Some("hosts, Editor, Minimized, Runs as administrator")
    );
    assert_eq!(
        named(&found, "sw-item-2"),
        Some(("Plan, Browser".into(), Some(true)))
    );
    assert!(named(&found, "sw-hint").is_some());
    assert!(named(&found, "sw-preview").is_some());
}

#[test]
fn the_empty_block_and_the_message_are_named() {
    let h = Harness::new(snapshot(&[]));
    h.press(Open::Pinned);
    h.ready();
    let found = elements(&h);
    assert_eq!(
        named(&found, "sw-empty").map(|e| e.0).as_deref(),
        Some("No open windows. Press Esc to close.")
    );
}

/// The layout half of a click while holding: the field's own place takes it, even before the
/// entrance is over.
#[test]
fn a_click_in_the_middle_of_the_search_field_starts_search_mode() {
    let h = Harness::open(four());
    h.advance(250);
    let ui = h.opening().ui.clone_strong();
    let field = ElementHandle::find_by_accessible_label(&ui, "Search windows")
        .next()
        .expect("the search field");
    let (at, size) = (field.absolute_position(), field.size());
    let position = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    let button = PointerEventButton::Left;
    assert_eq!(h.opening().session.borrow().mode(), Mode::Held);
    ui.window()
        .dispatch_event(WindowEvent::PointerPressed { position, button });
    ui.window()
        .dispatch_event(WindowEvent::PointerReleased { position, button });
    let session = h.opening();
    let session = session.session.borrow();
    assert_eq!(session.mode(), Mode::Search);
    assert!(session.hint().contains("Enter to switch"));
}
