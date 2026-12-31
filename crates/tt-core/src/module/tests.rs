use std::cell::{Cell, RefCell};

use super::*;
use crate::Environment;

fn hotkey(text: &str) -> Option<Hotkey> {
    Some(text.parse().expect("valid hotkey"))
}

#[test]
fn ids_and_names_are_stable() {
    assert_eq!(
        ModuleId::ALL.map(ModuleId::id),
        [
            "advanced_copy",
            "desk_notes",
            "always_on_top",
            "color_picker",
            "awake",
            "converter",
            "compare_format",
            "performance",
            "screen_capture",
            "http_client"
        ]
    );
    assert_eq!(ModuleId::AlwaysOnTop.display_name(), "Always On Top");
}

#[test]
fn fallback_applies_only_to_the_default_hotkey() {
    let default = hotkey("Win+Shift+V");
    let fallback = "Ctrl+Alt+V".parse().expect("valid hotkey");
    let kept = HotkeyBinding::new("popup", "Popup", default).with_fallback(default, fallback);
    assert_eq!(kept.fallback, Some(fallback));
    for chosen in [hotkey("Ctrl+Alt+V"), None] {
        let binding = HotkeyBinding::new("popup", "Popup", chosen).with_fallback(default, fallback);
        assert_eq!(binding.fallback, None);
    }
}

#[test]
fn conflicts_name_every_action_and_ignore_unassigned() {
    let bindings = [
        (
            ModuleId::AdvancedCopy,
            vec![
                HotkeyBinding::new("popup", "Popup", hotkey("Win+Shift+V")),
                HotkeyBinding::new("json", "JSON", None),
                HotkeyBinding::new("append", "Append copy", hotkey("Ctrl+Alt+A")),
            ],
        ),
        (
            ModuleId::ColorPicker,
            vec![
                HotkeyBinding::new("pick", "Pick a color", hotkey("shift+win+v")),
                HotkeyBinding::new("other", "Other", None),
            ],
        ),
    ];
    let conflicts = find_conflicts(&bindings);
    assert_eq!(conflicts.len(), 1);
    assert_eq!(Some(conflicts[0].hotkey), hotkey("Win+Shift+V"));
    let labels: Vec<_> = conflicts[0]
        .actions
        .iter()
        .map(|action| (action.module, action.label))
        .collect();
    assert_eq!(
        labels,
        [
            (ModuleId::AdvancedCopy, "Popup"),
            (ModuleId::ColorPicker, "Pick a color")
        ]
    );
}

#[derive(Default)]
struct Host {
    notices: RefCell<Vec<(ModuleId, Notice)>>,
    refreshes: Cell<u32>,
    opened: Cell<Option<ModuleId>>,
    settings: RefCell<Settings>,
    failed: Cell<Option<ModuleId>>,
}

impl AppHost for Host {
    fn show_notice(&self, from: ModuleId, notice: Notice) {
        self.notices.borrow_mut().push((from, notice));
    }

    fn refresh_status(&self) {
        self.refreshes.set(self.refreshes.get() + 1);
    }

    fn open_settings(&self, page: ModuleId) {
        self.opened.set(Some(page));
    }

    fn edit_settings(&self, edit: SettingsEdit) {
        edit(&mut self.settings.borrow_mut());
    }

    fn report_failure(&self, module: ModuleId) {
        self.failed.set(Some(module));
    }

    fn appearance(&self) -> Appearance {
        Appearance {
            dark: true,
            accent: Rgb(0, 0, 0),
            high_contrast: None,
        }
    }

    fn play_sounds(&self) -> bool {
        true
    }
}

#[test]
fn context_forwards_to_the_host_with_the_sender() {
    let host = Rc::new(Host::default());
    let paths = AppPaths::resolve(&Environment {
        data_dir: Some("D:/data".into()),
        ..Environment::default()
    })
    .expect("resolves");
    let context = ModuleContext::new(ModuleId::Awake, host.clone(), Rc::new(paths));

    context.show_notice("Awake ended");
    let action = NoticeAction {
        label: "Open settings".into(),
        id: "open",
    };
    context.show_notice_with_action("Off", action.clone());
    context.refresh_status();
    context.open_settings(ModuleId::Awake);

    let notices = host.notices.borrow();
    assert_eq!(notices[0].0, ModuleId::Awake);
    assert_eq!(notices[0].1.action, None);
    assert_eq!(notices[1].1.action, Some(action));
    assert_eq!(host.refreshes.get(), 1);
    assert_eq!(host.opened.get(), Some(ModuleId::Awake));
    assert!(context.paths().colors_file().starts_with("D:/data"));
}

#[test]
fn a_new_tray_item_is_an_enabled_leaf() {
    let item = TrayItem::new("Unpin all", "unpin-all");
    assert!(item.enabled && !item.checked && item.children.is_empty());
    assert_eq!(item.action, "unpin-all");
}

#[test]
fn the_guard_reports_a_panic_and_settings_edits_reach_the_host() {
    let host = Rc::new(Host::default());
    let paths = AppPaths::resolve(&Environment {
        data_dir: Some("D:/data".into()),
        ..Environment::default()
    })
    .expect("resolves");
    let context = ModuleContext::new(ModuleId::Awake, host.clone(), Rc::new(paths));
    assert_eq!(context.guard(|| 1), Some(1));
    assert_eq!(host.failed.get(), None);
    assert_eq!(context.guard(|| -> u8 { panic!("boom") }), None);
    assert_eq!(host.failed.get(), Some(ModuleId::Awake));

    context.edit_settings(|settings| settings.general.play_sounds = false);
    assert!(!host.settings.borrow().general.play_sounds);
    assert!(context.appearance().dark && context.play_sounds());
}
