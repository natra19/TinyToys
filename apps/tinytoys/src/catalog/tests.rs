use std::collections::HashSet;

use super::*;

#[test]
fn every_tool_is_listed_once_and_its_group_is_contiguous() {
    assert_eq!(TOOLS.len(), ModuleId::ALL.len());
    assert!(ModuleId::ALL.iter().all(|module| TOOLS.contains(module)));
    let mut groups: Vec<&str> = TOOLS.iter().map(|module| group(*module)).collect();
    groups.dedup();
    assert_eq!(
        groups,
        ["Capture", "Clipboard & notes", "Desktop", "Developer"]
    );
}

#[test]
fn the_actions_follow_the_tools_and_end_with_the_shell() {
    assert_eq!(ACTIONS.len(), ALL_ACTIONS.len());
    let mut owners: Vec<Owner> = ACTIONS.iter().map(|action| action.owner).collect();
    owners.dedup();
    let tools = TOOLS.iter().map(|module| Owner::Tool(*module));
    assert_eq!(owners[..TOOLS.len()], tools.collect::<Vec<_>>());
    assert!(
        owners[TOOLS.len()..]
            .iter()
            .all(|owner| matches!(owner, Owner::Shell(_)))
    );
    let ids = |module| -> Vec<&str> {
        let settings = Settings::default();
        bindings(module, &settings)
            .iter()
            .map(|b| b.action)
            .collect()
    };
    assert_eq!(
        ids(ModuleId::ScreenCapture),
        [
            "capture-screen",
            "record-screen",
            "capture-window",
            "capture-last-region",
            "open-capture-card"
        ]
    );
    assert_eq!(ids(ModuleId::HttpClient), ["open-http-client"]);
}

#[test]
fn default_and_fallback_hotkeys_collide_with_nothing() {
    let mut seen = HashSet::new();
    for action in ACTIONS {
        let default = action.default_hotkey();
        for hotkey in default
            .into_iter()
            .chain(action.fallback.map(|make| make()))
        {
            assert!(seen.insert(hotkey.to_string()), "{hotkey}: {}", action.id);
        }
    }
    let settings = Settings::default();
    let capture = bindings(ModuleId::ScreenCapture, &settings);
    assert_eq!(
        capture
            .iter()
            .map(|b| b.preferred.map(|h| h.to_string()))
            .collect::<Vec<_>>(),
        [
            Some("Win+Shift+Z".to_owned()),
            Some("Win+Shift+E".to_owned()),
            None,
            None,
            None
        ]
    );
}

#[test]
fn quick_access_runs_actions_of_the_new_tools_that_exist() {
    const NEW: [ModuleId; 2] = [ModuleId::ScreenCapture, ModuleId::HttpClient];
    let pinned: Vec<_> = tt_core::quick_access::ToolAction::ALL
        .iter()
        .filter(|action| NEW.contains(&action.module()))
        .map(|action| (action.name(), action.module_action()))
        .collect();
    assert_eq!(
        pinned,
        [
            ("Capture screen", screen_capture::CAPTURE),
            (
                "Capture active window",
                screen_capture::CAPTURE_ACTIVE_WINDOW,
            ),
            ("Capture last region", screen_capture::CAPTURE_LAST_REGION),
            ("Captures", screen_capture::OPEN_LIBRARY),
            ("HTTP Client", http_client::OPEN),
        ]
    );
}
