//! Disabling and enabling the real module, with the testing backend instead of a screen.

use std::rc::Rc;
use std::time::Duration;

use tt_core::paths::Environment;
use tt_core::{AppHost, AppPaths, Appearance, Notice, Rgb, SettingsEdit};

use super::*;

mod crash;

struct Host;

impl AppHost for Host {
    fn show_notice(&self, _: ModuleId, _: Notice) {}
    fn refresh_status(&self) {}
    fn open_settings(&self, _: ModuleId) {}
    fn edit_settings(&self, _: SettingsEdit) {}
    fn report_failure(&self, _: ModuleId) {}
    fn appearance(&self) -> Appearance {
        Appearance {
            dark: false,
            accent: Rgb(0, 0, 0),
            high_contrast: None,
        }
    }
    fn play_sounds(&self) -> bool {
        false
    }
}

fn context(root: std::path::PathBuf) -> (ModuleContext, Rc<AppPaths>) {
    let environment = Environment {
        data_dir: Some(root.into()),
        ..Environment::default()
    };
    let paths = Rc::new(AppPaths::resolve(&environment).expect("paths"));
    let context = ModuleContext::new(ModuleId::DeskNotes, Rc::new(Host), paths.clone());
    (context, paths)
}

/// Handles the next reply of the worker, as the event loop would.
fn receive(running: &Rc<Running>) {
    running.run(|engine| {
        let out = engine.io.wait(Duration::from_secs(10)).expect("a reply");
        engine.receive(out);
    });
}

#[test]
fn disabling_saves_and_leaves_nothing_behind_and_enabling_restores() {
    i_slint_backend_testing::init_no_event_loop();
    let root = tempfile::tempdir().expect("temporary folder");
    let (context, paths) = context(root.path().into());
    let settings = Settings::default();
    let mut module = DeskNotes::new(|_| Vec::new());

    module.start(context.clone(), &settings).expect("start");
    let running = Rc::downgrade(module.running.as_ref().expect("running"));
    receive(module.running.as_ref().expect("running"));
    module.on_action("new-note");
    // no event loop: the text is only in the window
    module.run(|engine| engine.windows()[0].insert_text("unsaved").expect("fits"));
    module.stop();

    assert!(running.upgrade().is_none(), "engine, timer or worker left");
    assert!(ACTIVE.with_borrow(Weak::upgrade).is_none());
    let files: Vec<String> = std::fs::read_dir(paths.notes_dir())
        .expect("notes")
        .filter_map(|e| std::fs::read_to_string(e.expect("entry").path()).ok())
        .collect();
    assert!(matches!(&files[..], [text] if text.ends_with("unsaved")));

    module.start(context, &settings).expect("start again");
    let running = module.running.as_ref().expect("running");
    receive(running);
    let texts: Vec<String> = running
        .engine
        .borrow()
        .windows()
        .iter()
        .map(|w| w.text())
        .collect();
    assert_eq!(texts, ["unsaved"]);
    module.stop();
}
