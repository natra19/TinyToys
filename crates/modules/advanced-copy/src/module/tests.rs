use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use i_slint_backend_testing::{ElementQuery, mock_elapsed_time};
use tt_core::convert::Format;
use tt_core::paths::Environment;
use tt_core::{AppHost, AppPaths, Appearance, Notice, Rgb, SettingsEdit};

use super::*;
use crate::popup::Current;

fn labels(collected: usize, restorable: bool) -> Vec<String> {
    let items = tray_entries(collected, restorable);
    items.into_iter().map(|item| item.label).collect()
}

#[test]
fn the_tray_lists_only_what_applies() {
    assert!(labels(0, false).is_empty());
    assert_eq!(labels(1, false), ["Clear collection (1 item)"]);
    assert_eq!(
        labels(2, true),
        ["Clear collection (2 items)", "Restore previous clipboard"]
    );
}

#[test]
fn the_restore_entry_sends_the_restore_action() {
    let items = tray_entries(0, true);
    assert_eq!(items[0].action, RESTORE);
}

struct SettingsHost {
    opened: RefCell<Vec<ModuleId>>,
    popup_closed_before_open: Cell<bool>,
    check_closed: RefCell<Option<Rc<dyn Fn() -> bool>>>,
}

impl Default for SettingsHost {
    fn default() -> Self {
        Self {
            opened: RefCell::default(),
            popup_closed_before_open: Cell::new(false),
            check_closed: RefCell::default(),
        }
    }
}

impl AppHost for SettingsHost {
    fn show_notice(&self, _: ModuleId, _: Notice) {}
    fn refresh_status(&self) {}
    fn open_settings(&self, page: ModuleId) {
        let closed = self
            .check_closed
            .borrow()
            .as_ref()
            .is_some_and(|check| check());
        self.popup_closed_before_open.set(closed);
        self.opened.borrow_mut().push(page);
    }
    fn edit_settings(&self, _: SettingsEdit) {}
    fn report_failure(&self, _: ModuleId) {}
    fn appearance(&self) -> Appearance {
        Appearance {
            dark: false,
            accent: Rgb(0, 95, 184),
            high_contrast: None,
        }
    }
    fn play_sounds(&self) -> bool {
        false
    }
}

#[test]
fn clicking_app_settings_closes_the_popup_before_opening_advanced_copy_settings() {
    i_slint_backend_testing::init_no_event_loop();
    let host = Rc::new(SettingsHost::default());
    let paths = Rc::new(
        AppPaths::resolve(&Environment {
            data_dir: Some("unused".into()),
            ..Environment::default()
        })
        .expect("paths"),
    );
    let context = ModuleContext::new(ModuleId::AdvancedCopy, host.clone(), paths);
    let (_sender, events) = mpsc::channel();
    let running = Rc::new(Running {
        context,
        options: RefCell::new(Options::from_settings(&Settings::default().advanced_copy)),
        worker: RefCell::new(None),
        events,
        popup: RefCell::default(),
        status: Cell::default(),
        paste: RefCell::default(),
        preview: Arc::default(),
    });
    let check = Rc::clone(&running);
    *host.check_closed.borrow_mut() = Some(Rc::new(move || check.popup.borrow().is_none()));

    let current = Current {
        source: "Text, 5 characters".into(),
        formats: vec![Format::PlainText, Format::Json],
        private: false,
        cannot_restore: false,
        message: None,
        collected: 0,
    };
    let weak = Rc::downgrade(&running);
    let popup = Popup::build(current, &host.appearance(), move |event| {
        if let Some(running) = weak.upgrade() {
            running.popup_event(event);
        }
    })
    .expect("popup");
    let button = ElementQuery::from_root(popup.component())
        .match_predicate(|e| e.accessible_id().as_deref() == Some("popup-app-settings"))
        .find_first()
        .expect("settings button");
    *running.popup.borrow_mut() = Some(popup);

    button.invoke_accessible_default_action();
    mock_elapsed_time(Duration::from_millis(200));

    assert!(running.popup.borrow().is_none(), "popup closed");
    assert!(
        host.popup_closed_before_open.get(),
        "popup closed before open_settings was called"
    );
    assert!(
        running.paste.borrow().cancelled.load(Ordering::SeqCst),
        "no paste allowed"
    );
    assert_eq!(host.opened.borrow().as_slice(), [ModuleId::AdvancedCopy]);
}
