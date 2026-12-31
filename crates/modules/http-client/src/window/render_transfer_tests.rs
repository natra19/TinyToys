//! The Import dialog, the report and the Export dialog through the software renderer; see
//! `render_tests`.

use std::fs;
use std::path::{Path, PathBuf};

use super::desktop::Reply;
use super::render_tests::Screen;
use crate::transfer::tests::{At, POSTMAN, file};

const CURL: &str = "curl 'https://api.example.test/books' \\\n  -H 'Accept: application/json' \\\n  \
                    --data-raw '{\"title\":\"Moss\"}' \\\n  --retry 3 -F 'image=@cover.png'";

struct Scene {
    screen: Screen,
    folder: tempfile::TempDir,
}

impl Scene {
    fn new(dark: bool) -> Self {
        let scene = Self {
            screen: Screen::new(dark),
            folder: tempfile::tempdir().expect("folder"),
        };
        *scene.screen.setup.desktop.documents.borrow_mut() = Some(scene.folder.path().into());
        scene.screen.settle();
        scene
    }

    fn pick(&self, path: PathBuf) {
        let token = *self
            .screen
            .setup
            .desktop
            .picks
            .borrow()
            .last()
            .expect("a picker");
        self.screen.setup.reply(Reply::Picked {
            token,
            path: Some(path),
        });
        self.screen.settle();
    }

    fn save_as(&self, path: &Path) {
        let token = self
            .screen
            .setup
            .desktop
            .saves
            .borrow()
            .last()
            .expect("a dialog")
            .0;
        self.screen.setup.reply(Reply::Target {
            token,
            target: Some(Box::new(At(path.to_owned()))),
        });
        self.screen.settle();
    }

    fn choose(&self, kind: i32, path: PathBuf) {
        self.screen.act("imp-kind", kind);
        self.screen.act("imp-source", 0);
        self.pick(path);
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        file(self.folder.path(), name, text)
    }
}

/// A collection with many things to leave out.
fn noisy() -> String {
    let items: Vec<String> = (0..40)
        .map(|n| {
            format!(
                r#"{{"name": "Request number {n} with a rather long title that has to wrap",
                "event": [{{"listen": "test", "script": {{"exec": ["x"]}}}}],
                "protocolProfileBehavior": {{}},
                "request": {{"method": "GET", "url": "https://a.test/{n}",
                  "proxy": {{}}, "certificate": {{}},
                  "auth": {{"type": "hawk"}}}}}}"#
            )
        })
        .collect();
    format!(
        r#"{{"info": {{"name": "Noisy", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"}},
        "item": [{}]}}"#,
        items.join(",")
    )
}

fn imports(dark: bool) {
    let scene = Scene::new(dark);
    let screen = &scene.screen;
    screen.act("import", 0);
    screen.draw("import-curl-empty");
    screen.edit("import-curl", CURL);
    screen.draw("import-curl");
    screen.edit("import-curl", "wget https://a.test");
    screen.act("imp-run", 0);
    screen.draw("import-curl-failure");

    let bruno = scene
        .folder
        .path()
        .join("bookshop-bruno-collection-with-a-long-name");
    fs::create_dir_all(&bruno).expect("folder");
    let sources = [
        (1, "postman", "bookshop.postman_collection.json", POSTMAN),
        (2, "http", "bookshop.http", "GET https://a.test"),
        (4, "openapi", "bookshop.openapi.yaml", "openapi: 3.0.0\n"),
        (5, "har", "session.har", "{}"),
    ];
    for (kind, name, _, _) in sources {
        screen.act("imp-kind", kind);
        screen.draw(&format!("import-{name}-empty"));
    }
    screen.act("imp-kind", 3);
    screen.draw("import-bruno-empty");
    for (kind, name, source, text) in sources {
        scene.choose(kind, scene.file(source, text));
        screen.draw(&format!("import-{name}"));
    }
    scene.choose(3, bruno);
    screen.draw("import-bruno");

    // working: the read is waiting
    scene.choose(1, scene.file("bookshop.json", POSTMAN));
    screen.setup.data(|d| d.invoke_act("imp-run".into(), 0));
    let jobs: Vec<_> = screen.setup.desktop.jobs.borrow_mut().drain(..).collect();
    screen.draw("import-working");
    screen.setup.desktop.jobs.borrow_mut().extend(jobs);
    screen.settle();
    screen.draw("import-report");

    screen.act("rep-open", 0);
    screen.act("import", 0);
    scene.choose(4, scene.file("old.yaml", "swagger: '2.0'\n"));
    screen.act("imp-run", 0);
    screen.draw("import-failure");

    // the name is taken now
    scene.choose(1, scene.file("bookshop.json", POSTMAN));
    screen.act("imp-run", 0);
    screen.draw("import-report-name-clash");
    screen.act("dialog-cancel", 0);

    screen.act("import", 0);
    let env = r#"{"staging": {"base": "https://staging.a.test"}}"#;
    scene.choose(2, scene.file("http-client.env.json", env));
    screen.draw("import-environments");
    screen.act("imp-into", 1);
    screen.draw("import-environments-into");
    screen.act("imp-run", 0);
    screen.draw("import-report-none");
    screen.act("dialog-cancel", 0);

    screen.act("import", 0);
    scene.choose(1, scene.file("noisy.json", &noisy()));
    screen.act("imp-run", 0);
    screen.draw("import-report-many");
}

fn exports(dark: bool) {
    let scene = Scene::new(dark);
    let screen = &scene.screen;
    screen.act("import", 0);
    scene.choose(1, scene.file("bookshop.json", POSTMAN));
    screen.act("imp-run", 0);
    let environments = scene
        .folder
        .path()
        .join("TinyToys HTTP/book-shop/environments");
    fs::create_dir_all(&environments).expect("folder");
    let text = "format = 1\nname = \"local\"\n";
    fs::write(environments.join("local.toml"), text).expect("writes");
    screen.act("rep-open", 0);
    screen.act("tree-menu", 0);
    screen.draw("export-menu");
    screen.pick(6);
    screen.draw("export-no-target");
    screen.act("exp-target", 0);
    scene.save_as(&scene.folder.path().join("bookshop.postman_collection.json"));
    screen.draw("export");
    screen.act("exp-secrets", 0);
    screen.draw("export-secrets");
    let beside = scene.folder.path().join("local.postman_environment.json");
    fs::write(beside, "mine").expect("writes");
    screen.act("exp-run", 0);
    screen.draw("export-replace");
    screen.act("exp-cancel", 0);
    screen.act("exp-format", 1);
    screen.draw("export-http");
    fs::create_dir_all(scene.folder.path().join("taken.http")).expect("folder");
    screen.act("exp-target", 0);
    scene.save_as(&scene.folder.path().join("taken.http"));
    screen.act("exp-run", 0);
    screen.draw("export-failure");
}

/// Twelve environments whose names are all taken, then twelve files to be replaced.
fn crowded(dark: bool) {
    let scene = Scene::new(dark);
    let screen = &scene.screen;
    screen.act("import", 0);
    scene.choose(1, scene.file("bookshop.json", POSTMAN));
    screen.act("imp-run", 0);
    screen.act("rep-open", 0);
    let names: Vec<String> = (10..22)
        .map(|n| format!(r#""environment-{n}": {{"a": "1"}}"#))
        .collect();
    let env = format!("{{{}}}", names.join(","));
    for _ in 0..2 {
        screen.act("import", 0);
        scene.choose(2, scene.file("http-client.env.json", &env));
        screen.act("imp-into", 1);
        screen.act("imp-run", 0);
        screen.act("dialog-cancel", 0);
    }
    screen.act("import", 0);
    scene.choose(2, scene.file("http-client.env.json", &env));
    screen.act("imp-into", 1);
    screen.act("imp-run", 0);
    screen.draw("import-report-many-clashes");
    screen.act("dialog-cancel", 0);

    // the first export makes the environment files, the second is asked about them
    for name in ["first.json", "second.json"] {
        screen.act("tree-menu", 0);
        screen.pick(6);
        // the tallest case: the warning about secrets above the question
        screen.act("exp-secrets", 0);
        screen.act("exp-target", 0);
        scene.save_as(&scene.folder.path().join(name));
        screen.act("exp-run", 0);
    }
    screen.draw("export-replace-many");
}

#[test]
fn crowded_states_light() {
    crowded(false);
}

#[test]
fn crowded_states_dark() {
    crowded(true);
}

#[test]
fn import_states_light() {
    imports(false);
}

#[test]
fn import_states_dark() {
    imports(true);
}

#[test]
fn export_states_light() {
    exports(false);
}

#[test]
fn export_states_dark() {
    exports(true);
}
