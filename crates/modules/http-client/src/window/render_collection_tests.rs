//! The collection states through the software renderer; see `render_tests`.

use std::path::PathBuf;

use tt_http::model::{
    Collection, Environment, FORMAT, Folder, Request, Row, Variable, VariableValue,
};
use tt_http::store::local::{SecretName, Source};
use tt_http::store::trust::CollectionKey;
use tt_http::store::{CollectionDir, Expected, RelPath};

use super::desktop::Reply;
use super::render_tests::Screen;
use super::trust_tests::put;
use crate::request::empty_request;

fn rel(path: &str) -> RelPath {
    RelPath::parse(path).expect("a path")
}

fn variable(name: &str, value: VariableValue) -> Variable {
    Variable {
        name: name.to_owned(),
        value,
    }
}

fn request(name: &str, method: &str, url: &str) -> Request {
    Request {
        name: name.to_owned(),
        method: method.to_owned(),
        url: url.to_owned(),
        headers: vec![Row {
            name: "X-Key".to_owned(),
            value: "{{key}}".to_owned(),
            enabled: true,
        }],
        ..empty_request()
    }
}

pub(super) fn shop(parent: &std::path::Path) -> CollectionDir {
    let dir = CollectionDir::create(
        parent,
        "Bookshop API",
        [7; 16],
        tt_win::atomic_file::move_new,
    )
    .expect("a collection");
    let file = rel("collection.toml");
    let mut model = dir.read::<Collection>(&file).expect("read").model;
    model.variables = vec![
        variable(
            "base",
            VariableValue::Plain("http://api.example.test".to_owned()),
        ),
        variable("key", VariableValue::Secret),
    ];
    dir.save(&file, &model, Expected::Overwrite).expect("saved");
    std::fs::create_dir_all(dir.root().join("Books")).expect("folder");
    let folder = Folder {
        format: FORMAT,
        name: "Books".to_owned(),
        order: Vec::new(),
        auth: tt_http::model::Auth::Inherit,
        headers: Vec::new(),
        variables: Vec::new(),
    };
    put(&dir, &rel("Books/folder.toml"), &folder);
    for (file, name, method) in [
        ("Books/list.toml", "List books", "GET"),
        ("Books/add.toml", "Add a book", "POST"),
        ("health.toml", "Health", "GET"),
    ] {
        let model = request(name, method, "{{base}}/books?page={{page}}");
        put(&dir, &rel(file), &model);
    }
    std::fs::write(dir.root().join("broken.toml"), "name = \"x").expect("file");
    std::fs::create_dir_all(dir.root().join("environments")).expect("folder");
    for name in ["local", "staging"] {
        let model = Environment {
            format: FORMAT,
            name: name.to_owned(),
            variables: vec![
                variable("page", VariableValue::Plain("2".to_owned())),
                variable("token", VariableValue::Secret),
            ],
        };
        put(&dir, &rel(&format!("environments/{name}.toml")), &model);
    }
    dir
}

fn row(screen: &Screen, name: &str) -> i32 {
    use slint::Model;
    let at = screen
        .setup
        .data(|d| d.get_tree().iter().position(|row| row.name == name));
    i32::try_from(at.expect("a row")).expect("small")
}

fn scenes(dark: bool) {
    let parent = tempfile::tempdir().expect("folder");
    let dir = shop(parent.path());
    let screen = Screen::new(dark);
    screen.draw("tree-empty");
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
    let id = dir
        .read::<Collection>(&rel("collection.toml"))
        .expect("read")
        .model
        .id;
    let key = CollectionKey::new(&id, dir.root()).expect("an id");
    screen.setup.window(|w| {
        w.inner().local.lock().secrets.set(
            &key,
            SecretName::CollectionVariable("key".to_owned()),
            "hunter2",
            true,
            Source::Typed,
        );
    });
    screen.settle();
    if screen.setup.data(|d| {
        use slint::Model;
        d.get_tree().row_count() == 1
    }) {
        screen.act("tree-click", 0);
    }
    screen.act("tree-click", row(&screen, "Books"));
    screen.act("tree-double", row(&screen, "List books"));
    screen.draw("tree");
    screen.act("tree-menu", row(&screen, "List books"));
    screen.draw("tree-menu");
    screen.setup.data(|d| d.set_menu_open(false));
    screen.edit("search", "book");
    screen.draw("search");
    screen.edit("search", "");
    screen.edit("url", "{{base}}/books?page={{page}}&q={{gone}}");
    screen.draw("unsaved");
    screen.act("variable-card", 0);
    screen.draw("variable-card");
    screen.act("card-close-variable", 0);
    let changed = request("List books", "GET", "{{base}}/changed");
    put(&dir, &rel("Books/list.toml"), &changed);
    screen.act("save", 0);
    screen.draw("conflict");
    screen.act("question", -1);
    screen.act("environments", 0);
    screen.act("env-show", 0);
    screen.draw("environments");
    screen.act("environments", 0);
    screen.act("tree-double", row(&screen, "Health"));
    screen.edit("url", "http://api.example.test/health");
    screen.act("send", 0);
    screen.setup.desktop.requests.borrow_mut().clear();
    screen.act("new-tab", 0);
    screen.act("tree-double", row(&screen, "Add a book"));
    screen.edit("url", "http://other-host.example.test/books");
    screen.act("send", 0);
    screen.draw("trust-host");
    screen.act("question", -1);
    screen.act("tree-key", 5);
    screen.draw("delete");
    screen.act("question", -1);
    screen.act("new-tab", 0);
    screen.edit("url", "http://api.example.test/new");
    screen.act("save", 0);
    screen.draw("save-as");
    screen.act("dialog-cancel", 0);
    screen.edit("url", "http://api.example.test/upload");
    let outside = parent.path().join("notes.txt");
    std::fs::write(&outside, "private").expect("file");
    let mut upload = request("Upload", "POST", "http://api.example.test/upload");
    upload.headers.clear();
    upload.body = tt_http::model::Body::File {
        file: outside.to_string_lossy().into_owned(),
        content_type: None,
    };
    put(&dir, &rel("upload.toml"), &upload);
    screen.act("focused", 0);
    screen.act("tree-double", row(&screen, "Upload"));
    screen.act("send", 0);
    screen.draw("trust-file");
}

/// Presses on `Health` and holds it `part` pixels below the top of the `Books` row.
fn hold_over_books(screen: &Screen, part: f32) {
    let find = |label: &str| {
        i_slint_backend_testing::ElementQuery::from_root(&screen.setup.ui())
            .match_predicate({
                let label = label.to_owned();
                move |e| e.accessible_label().is_some_and(|l| l.starts_with(&label))
            })
            .find_all()
            .into_iter()
            .find(|e| e.absolute_position().x < 200.0 && e.absolute_position().y > 60.0)
            .expect("a row of the tree")
            .absolute_position()
    };
    let (health, books) = (find("GET Health"), find(" Books,"));
    let ui = screen.setup.ui();
    let window = slint::ComponentHandle::window(&ui);
    let at = |y: f32| slint::LogicalPosition::new(health.x + 60.0, y);
    window.dispatch_event(slint::platform::WindowEvent::PointerPressed {
        position: at(health.y + 14.0),
        button: slint::platform::PointerEventButton::Left,
    });
    // a scrollable list holds a press back for a moment
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(200));
    screen.settle();
    for y in [health.y, books.y + part] {
        window.dispatch_event(slint::platform::WindowEvent::PointerMoved { position: at(y) });
        screen.settle();
    }
}

fn release(screen: &Screen) {
    screen.act("escape", 0);
    let ui = screen.setup.ui();
    slint::ComponentHandle::window(&ui).dispatch_event(
        slint::platform::WindowEvent::PointerReleased {
            position: slint::LogicalPosition::new(0.0, 0.0),
            button: slint::platform::PointerEventButton::Left,
        },
    );
    screen.settle();
}

/// The settings, the drag marks and the highlight of the body editor.
fn settings_scenes(dark: bool) {
    let parent = tempfile::tempdir().expect("folder");
    let dir = shop(parent.path());
    let screen = Screen::new(dark);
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
    if screen.setup.data(|d| {
        use slint::Model;
        d.get_tree().row_count() == 1
    }) {
        screen.act("tree-click", 0);
    }
    screen.act("tree-click", row(&screen, "Books"));

    screen.act("tree-menu", 0);
    screen.pick(5);
    // a click would have closed the menu
    screen.setup.data(|d| d.set_menu_open(false));
    screen.act("auth-kind", 3);
    screen.edit("auth-secret", "hunter2");
    screen.edit("set-headers:0:name", "Accept");
    screen.edit("set-headers:0:value", "application/json");
    screen.draw("settings-collection-edited");
    screen.act("save", 0);
    screen.draw("settings-collection-saved");
    screen.act("tree-menu", row(&screen, "Books"));
    screen.pick(0);
    screen.setup.data(|d| d.set_menu_open(false));
    screen.edit("set:0:name", "page");
    screen.edit("set:0:value", "3");
    screen.draw("settings-folder");
    screen.act("save", 0);
    screen.act("set-close", 0);

    for (name, part) in [("drag-line", 2.0), ("drag-into", 14.0)] {
        hold_over_books(&screen, part);
        screen.at(name, 1100, 720);
        release(&screen);
        // below 960 wide the tree is in the drawer
        screen.screen.set_size(slint::PhysicalSize::new(800, 520));
        screen.settle();
        screen.act("sidebar", 0);
        hold_over_books(&screen, part);
        screen.at(&format!("{name}-min"), 800, 520);
        release(&screen);
        screen.act("sidebar", 0);
        screen.screen.set_size(slint::PhysicalSize::new(1100, 720));
        screen.settle();
    }

    screen.act("tree-double", row(&screen, "Add a book"));
    screen.act("section", 2);
    screen.act("body-kind", 1);
    screen.edit(
        "body",
        "{\n  \"base\": \"{{base}}\",\n  \"gone\": \"{{missing}}\"\n}",
    );
    screen.draw("body-highlight");
}

#[test]
fn the_settings_and_drag_states_render_in_light() {
    settings_scenes(false);
}

#[test]
fn the_settings_and_drag_states_render_in_dark() {
    settings_scenes(true);
}

#[test]
fn the_collection_states_render_in_light() {
    scenes(false);
}

#[test]
fn the_collection_states_render_in_dark() {
    scenes(true);
}

/// Rename, move, delete, settings and export, taken from the menu as the user takes them.
#[test]
fn a_command_of_the_row_menu_closes_it_before_its_dialog_or_view() {
    let parent = tempfile::tempdir().expect("folder");
    let dir = shop(parent.path());
    let screen = Screen::new(false);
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
    if screen.setup.data(|d| {
        use slint::Model;
        d.get_tree().row_count() == 1
    }) {
        screen.act("tree-click", 0);
    }
    // of a folder: settings, rename, move, delete; of the collection: settings, export
    let taken = [
        ("Books", 0),
        ("Books", 3),
        ("Books", 5),
        ("Books", 8),
        ("Bookshop API", 2),
        ("Bookshop API", 5),
        ("Bookshop API", 6),
    ];
    for (name, command) in taken {
        screen.act("tree-menu", row(&screen, name));
        assert!(screen.setup.data(|d| d.get_menu_open()), "{name}");
        screen.pick(command);
        let shown = screen
            .setup
            .data(|d| d.get_dialog() != 0 || d.get_set_open());
        assert!(shown, "{name} {command}");
        screen.act("dialog-cancel", 0);
        screen.act("set-close", 0);
    }
}
