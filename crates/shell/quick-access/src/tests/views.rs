//! All apps, search and Recent, and what Recent keeps on disk.

use slint::ComponentHandle;
use tt_win::shell_items::{App, ShellTarget};

use super::fake::Setup;
use super::fixtures::{LOOSE, window};

const HISTORY: &str = "quick-access-recent.toml";

fn apps() -> Option<Vec<App>> {
    let app = |name: &str, id: &str| App {
        name: name.to_owned(),
        app_id: id.to_owned(),
        exe: None,
    };
    Some(vec![
        app("Abacus", "Contoso.Abacus"),
        app("Contoso Mail", "Contoso.Mail"),
        app("Zebra", "Contoso.Zebra"),
    ])
}

fn with_apps() -> Setup {
    i_slint_backend_testing::init_no_event_loop();
    let setup = Setup::closed(Some(LOOSE));
    setup.desktop.shell.0.lock().expect("fake").apps = apps();
    setup
}

fn history(setup: &Setup) -> Option<String> {
    std::fs::read_to_string(setup.folder.path().join(HISTORY)).ok()
}

fn asked(setup: &Setup, what: &str) -> usize {
    let disk = setup.desktop.shell.0.lock().expect("fake");
    disk.asked.iter().filter(|a| *a == what).count()
}

#[test]
fn all_apps_reads_the_apps_only_when_asked_and_pins_one() {
    let setup = with_apps();
    setup.show();
    assert_eq!((asked(&setup, "apps"), asked(&setup, "windows")), (0, 1));
    setup.click("qa-view-all");
    assert_eq!(asked(&setup, "apps"), 1);
    assert_eq!(setup.shown(), ["Abacus", "Contoso Mail", "Zebra"]);
    assert_eq!(setup.qa(|qa| qa.get_count()), "3 apps");
    assert_eq!(setup.label("qa-pin-0"), "Pin Abacus");
    setup.click("qa-pin-0");
    assert!(setup.file().expect("a file").contains("Contoso.Abacus"));
    assert_eq!(setup.label("qa-pin-0"), "Show Abacus in Pinned");
}

#[test]
fn a_search_lists_pins_before_the_other_apps() {
    let setup = with_apps();
    setup.show();
    setup.type_text("a");
    let shown = setup.shown();
    let abacus = shown.iter().position(|n| n == "Abacus").expect("an app");
    let mail = shown
        .iter()
        .position(|n| n.starts_with("Contoso Mail"))
        .expect("a pin");
    assert!(mail < abacus, "{shown:?}");
    assert_eq!(
        shown
            .iter()
            .filter(|n| n.starts_with("Contoso Mail"))
            .count(),
        1
    );
}

#[test]
fn a_start_from_quick_access_is_recorded_as_an_id_and_a_time_only() {
    let setup = with_apps();
    setup.show();
    setup.click("qa-item-0-2");
    setup.answer(Ok(()));
    setup.settle();
    let saved = history(&setup).expect("a history");
    assert!(saved.contains("Contoso.Mail"), "{saved}");
    assert!(!saved.contains("Contoso Mail"), "no names: {saved}");
    setup.show();
    setup.click("qa-view-recent");
    assert_eq!(setup.shown().len(), 1);
    assert!(setup.shown()[0].starts_with("Contoso Mail"));
}

#[test]
fn clearing_keeps_the_open_apps_and_turning_off_deletes_the_file() {
    let setup = with_apps();
    setup.desktop.shell.0.lock().expect("fake").windows =
        vec![window(1, "Contoso.Zebra", "Stripes", false)];
    std::fs::write(
        setup.folder.path().join(HISTORY),
        "version = 1\n[[entry]]\napp_id = \"Contoso.Abacus\"\nlaunched_at = 1000\n",
    )
    .expect("written");
    setup.show();
    setup.click("qa-view-recent");
    assert_eq!(setup.shown().len(), 2);
    assert!(setup.shown()[0].starts_with("Zebra") && setup.shown()[0].ends_with("running"));
    setup.click("qa-recent-clear");
    setup.click("qa-card-primary");
    assert_eq!(setup.shown().len(), 1);
    assert!(history(&setup).is_none());
    setup.click("qa-recent-toggle");
    setup.click("qa-card-primary");
    assert_eq!(setup.lines(), ["recent false"]);
    assert_eq!(setup.qa(|qa| qa.get_empty_title()), "Recent is off");
    setup.click("qa-empty-action");
    assert_eq!(setup.lines(), ["recent false", "recent true"]);
    assert_eq!(setup.shown().len(), 1);
}

#[test]
fn nothing_is_recorded_while_recent_is_off() {
    let setup = with_apps();
    setup.host.recent.set(false);
    setup.show();
    setup.click("qa-item-0-2");
    setup.answer(Ok(()));
    setup.settle();
    assert!(history(&setup).is_none());
}

/// All apps over forty apps, its list read and none of its icons loaded yet.
fn icons_waiting() -> Setup {
    i_slint_backend_testing::init_no_event_loop();
    let setup = Setup::closed(Some(LOOSE));
    let many = (0..40).map(|i| App {
        name: format!("App {i:02}"),
        app_id: format!("Contoso.{i:02}"),
        exe: None,
    });
    setup.desktop.shell.0.lock().expect("fake").apps = Some(many.collect());
    setup.show();
    setup
        .element("qa-view-all")
        .invoke_accessible_default_action();
    let read = setup.desktop.jobs.borrow_mut().pop_front();
    read.expect("the app list")();
    let posted = setup.desktop.posted.lock().expect("fake").pop_front();
    posted.expect("the list")();
    setup.desktop.shell.0.lock().expect("fake").loaded.clear();
    setup
}

fn loaded(setup: &Setup) -> Vec<String> {
    let disk = setup.desktop.shell.0.lock().expect("fake");
    disk.loaded
        .iter()
        .map(|target| match target {
            ShellTarget::App(id) => id.clone(),
            _ => String::new(),
        })
        .collect()
}

#[test]
fn the_icons_of_the_lines_in_view_come_first_and_then_the_rest() {
    let setup = icons_waiting();
    // scrolled to the twentieth line before the worker starts
    setup
        .ui()
        .global::<crate::ui::Qa>()
        .set_list_scroll(-20.0 * 44.0);
    setup.session().render();
    setup.settle();
    let order = loaded(&setup);
    // the first line is the heading of the letter
    assert_eq!(order.first().map(String::as_str), Some("Contoso.19"));
    assert_eq!(order.len(), 40);
    assert!(order.contains(&"Contoso.00".to_owned()), "the rest follow");
}

#[test]
fn closing_stops_the_icons_of_all_apps() {
    let setup = icons_waiting();
    setup.popup.close();
    setup.settle();
    assert!(loaded(&setup).is_empty());
}
