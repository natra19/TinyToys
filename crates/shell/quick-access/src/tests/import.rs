//! The first layout from Start, Import from Start, and the TinyToys rail.

use slint::Model;
use slint::platform::Key;
use tt_core::ModuleId;
use tt_core::quick_access::{Item, Target};

use super::fake::{Setup, settle};
use super::fixtures::SMALL;
use crate::ToolState;

fn app(name: &str) -> Item {
    let target = Target::App(format!("Contoso.{name}"));
    Item::new(target, Some(name.to_owned()))
}

fn pins() -> Option<Vec<Item>> {
    Some(["Ledger", "Mailroom", "Jotter"].map(app).to_vec())
}

/// A popup not opened yet, on a PC with `pins` in Start.
fn with_pins(layout: Option<&str>, pins: Option<Vec<Item>>) -> Setup {
    i_slint_backend_testing::init_no_event_loop();
    let setup = Setup::closed(layout);
    setup.desktop.shell.0.lock().expect("fake").pins = pins;
    setup
}

fn asked(setup: &Setup) -> usize {
    let disk = setup.desktop.shell.0.lock().expect("fake");
    disk.asked.iter().filter(|a| *a == "start").count()
}

fn rail(setup: &Setup) -> Vec<String> {
    setup.qa(|qa| qa.get_rail().iter().map(|e| e.name.to_string()).collect())
}

const OLD_DEFAULT: &str = "version = 1\n[[group]]\nname = \"TinyToys\"\ncolor = \"lilac\"\n\
                           icon = \"wrench\"\nsize = \"wide\"\nview = \"tiles\"\n\
                           [[group.item]]\ntype = \"action\"\nid = \"pick-color\"\n";

#[test]
fn prepare_writes_the_pins_before_the_first_opening() {
    let setup = with_pins(None, pins());
    setup.popup.prepare();
    settle(&setup.desktop);
    assert!(!setup.popup.is_open());
    let file = setup.file().expect("a file");
    assert!(file.contains("name = \"Pinned\"") && file.contains("Contoso.Jotter"));
    setup.show();
    assert_eq!(
        setup.shown(),
        ["Ledger, Pinned", "Mailroom, Pinned", "Jotter, Pinned"]
    );
    assert_eq!(asked(&setup), 1);
}

#[test]
fn opened_before_the_import_is_done_it_says_so_and_then_fills_in() {
    let setup = with_pins(None, pins());
    setup.popup.prepare();
    setup.popup.toggle(std::time::Instant::now());
    // the popup reads the layout before the import worker runs
    let load = setup
        .desktop
        .jobs
        .borrow_mut()
        .pop_back()
        .expect("the load");
    load();
    let shown = setup.desktop.posted.lock().expect("fake").pop_front();
    shown.expect("loaded")();
    assert_eq!(
        setup.qa(|qa| qa.get_empty_title()),
        "Reading your Start menu…"
    );
    assert_eq!(setup.element("qa-add").accessible_enabled(), Some(false));
    assert!(setup.find("qa-invite-add").is_none());
    setup.settle();
    assert_eq!(setup.shown().len(), 3);
    assert_eq!(setup.qa(|qa| qa.get_empty_title()), "");
    assert_eq!(setup.element("qa-add").accessible_enabled(), Some(true));
    assert_eq!(setup.selected(), "Ledger");
}

#[test]
fn a_failed_import_invites_and_is_not_tried_again() {
    let setup = with_pins(None, None);
    setup.show();
    assert_eq!(setup.qa(|qa| qa.get_empty_title()), "Add your apps");
    assert!(setup.find("qa-invite-add").is_some() && setup.find("qa-invite-import").is_some());
    assert_eq!(setup.file().as_deref(), Some("version = 1\n"));
    setup.popup.close();
    setup.show();
    assert_eq!(asked(&setup), 1);
    setup.click("qa-invite-import");
    assert_eq!(
        setup.label("qa-message"),
        "Couldn't find any apps pinned in Start."
    );
    assert!(setup.find("qa-undo").is_none());
}

#[test]
fn the_untouched_old_default_is_replaced_and_an_edited_layout_is_not() {
    let setup = with_pins(Some(OLD_DEFAULT), pins());
    setup.show();
    assert_eq!(setup.shown().len(), 3);
    assert!(!setup.file().expect("a file").contains("pick-color"));
}

#[test]
fn an_edited_layout_is_not_replaced() {
    let edited = with_pins(Some(SMALL), pins());
    edited.popup.prepare();
    edited.show();
    assert_eq!(asked(&edited), 0);
    assert_eq!(edited.file().as_deref(), Some(SMALL));
}

#[test]
fn import_from_start_adds_only_what_is_missing_and_can_be_undone() {
    let mut found = pins().expect("pins");
    found.push(app("Contoso Mail"));
    let setup = with_pins(Some(SMALL), Some(found));
    setup.show();
    setup.click("qa-more");
    setup.click("qa-import");
    assert_eq!(setup.label("qa-message"), "Added 3 apps from Start.");
    let file = setup.file().expect("a file");
    assert!(file.contains("Contoso.Jotter") && !file.contains("Contoso.Contoso Mail"));
    setup.click("qa-more");
    setup.click("qa-import");
    assert_eq!(
        setup.label("qa-message"),
        "Everything pinned in Start is already here."
    );
    setup.click("qa-undo");
    assert!(!setup.file().expect("a file").contains("Contoso.Jotter"));
}

#[test]
fn the_settings_page_opens_the_popup_and_imports() {
    let setup = with_pins(Some(SMALL), pins());
    setup.popup.open_and_import(std::time::Instant::now());
    setup.settle();
    assert!(setup.popup.is_open());
    assert_eq!(setup.label("qa-message"), "Added 3 apps from Start.");
}

#[test]
fn the_rail_lists_the_tools_that_are_on_and_runs_them() {
    let setup = with_pins(Some(SMALL), None);
    let off = [(ModuleId::Performance, ToolState::Off)];
    setup.host.tools.borrow_mut().extend(off);
    setup.show();
    assert_eq!(
        rail(&setup),
        [
            "Capture screen",
            "Pick a color",
            "New note",
            "Converter",
            "HTTP Client"
        ]
    );
    assert!(setup.find("qa-rail-open").is_some());
    setup.click("qa-rail-new-note");
    assert_eq!(setup.lines(), ["restore", "run new-note"]);
}

#[test]
fn the_rail_can_be_hidden() {
    let setup = with_pins(Some(SMALL), None);
    setup.host.show_tools.set(false);
    setup.show();
    assert!(setup.find("qa-rail-open").is_none());
    assert!(setup.find("qa-rail-new-note").is_none());
    setup.type_text("conv");
    assert_eq!(
        setup.qa(|qa| qa.get_empty_title()),
        "Nothing matches “conv”"
    );
}

#[test]
fn the_filter_finds_a_tool_of_the_rail_after_the_apps() {
    let setup = with_pins(Some(SMALL), None);
    setup.show();
    setup.type_text("conv");
    assert!(setup.shown().is_empty());
    let found = setup.qa(|qa| {
        let entries = qa.get_rail();
        entries
            .iter()
            .filter(|entry| entry.marked)
            .map(|entry| entry.name.to_string())
            .collect::<Vec<_>>()
    });
    assert_eq!(found, ["Converter"]);
    assert!(setup.qa(|qa| qa.get_rail_selected()));
    assert_eq!(setup.qa(|qa| qa.get_empty_title()), "");
    assert_eq!(setup.qa(|qa| qa.get_hint()), "Enter opens");
    setup.key(Key::Return);
    assert_eq!(setup.lines(), ["restore", "run open-converter"]);
}

#[test]
fn the_arrows_cross_from_the_board_to_the_rail() {
    let setup = with_pins(Some(SMALL), None);
    setup.show();
    setup.key(Key::DownArrow);
    for _ in 0..4 {
        setup.key(Key::RightArrow);
    }
    assert_eq!(setup.selected(), "");
    setup.key(Key::Return);
    assert!(!setup.popup.is_open());
    assert!(setup.lines()[1].starts_with("run "), "{:?}", setup.lines());
}
