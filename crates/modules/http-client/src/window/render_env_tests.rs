//! The environment states through the software renderer; see `render_tests`.

use std::path::PathBuf;

use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, SharedString};

use super::desktop::Reply;
use super::render_collection_tests::shop;
use super::render_tests::Screen;

fn press(screen: &Screen, key: impl Into<SharedString>) {
    let text = key.into();
    let ui = screen.setup.ui();
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text });
    screen.settle();
}

fn menu(screen: &Screen, open: bool) {
    screen.setup.data(|d| d.set_env_menu_open(open));
    screen.settle();
}

/// The URL typed by key, so that the list of variables opens where the caret is.
fn typed(screen: &Screen, text: &str) {
    screen.edit("url", "");
    screen.act("focus-url", 0);
    for c in text.chars() {
        press(screen, c.to_string());
    }
}

fn create(screen: &Screen, name: &str) {
    screen.act("env-new", 0);
    screen.edit("form-name", name);
    screen.act("form-ok", 0);
}

fn scenes(dark: bool) {
    let screen = Screen::new(dark);
    menu(&screen, true);
    screen.draw("env-menu-empty");
    menu(&screen, false);
    screen.act("environments", 0);
    screen.draw("env-view-none");
    screen.act("environments", 0);
    screen.act("env-new", 0);
    screen.draw("env-new");
    screen.edit("form-name", "local");
    screen.act("form-ok", 0);
    screen.draw("env-view-empty");
    screen.edit("env:0:name", "base_url");
    screen.edit("env:0:value", "https://api.example.com");
    screen.edit("env:1:name", "base_path");
    screen.edit("env:1:value", "/v2");
    screen.edit("env:2:name", "token");
    screen.act("env-toggle", 2);
    screen.edit("env:2:value", "s3cret");
    screen.draw("env-view");
    create(&screen, "staging");
    screen.act("env-show", 0);
    screen.draw("env-view-other");
    screen.act("env-show", 2);
    screen.draw("env-globals");
    screen.act("environments", 0);
    screen.act("env-choose", 0);
    menu(&screen, true);
    screen.draw("env-menu");
    menu(&screen, false);
    typed(&screen, "{{ba");
    screen.draw("completion");
    typed(&screen, "{{zz");
    screen.draw("completion-create");
    press(&screen, Key::Escape);
    screen.edit("url", "");
    screen.draw("env-start");

    // a request of a collection
    let parent = tempfile::tempdir().expect("folder");
    let dir = shop(parent.path());
    screen.act("open-collection", 0);
    let token = *screen
        .setup
        .desktop
        .picks
        .borrow()
        .last()
        .expect("a dialog");
    screen.setup.reply(Reply::Picked {
        token,
        path: Some(PathBuf::from(dir.root())),
    });
    screen.settle();
    let row = |name: &str| {
        use slint::Model;
        let at = screen
            .setup
            .data(|d| d.get_tree().iter().position(|row| row.name == name));
        at.and_then(|at| i32::try_from(at).ok())
    };
    if row("Books").is_none() {
        screen.act("tree-click", 0);
    }
    screen.act("tree-click", row("Books").expect("a folder"));
    screen.act("tree-double", row("List books").expect("a request"));
    screen.draw("env-collection-tab");
    menu(&screen, true);
    screen.draw("env-menu-collection");
    menu(&screen, false);
    screen.act("env-new", 0);
    screen.draw("env-new-collection");
    screen.act("dialog-cancel", 0);
    screen.act("environments", 0);
    screen.draw("env-view-collection");
    screen.act("environments", 0);
    screen.act("tree-menu", row("Books").expect("a folder"));
    screen.draw("folder-menu");
}

#[test]
fn the_environment_states_render_in_light() {
    scenes(false);
}

#[test]
fn the_environment_states_render_in_dark() {
    scenes(true);
}
