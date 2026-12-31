//! QA-01 to QA-04: opening and closing, the tray, the first run and the actions.

use e2e::{Desk, tray_icons, tray_menu, wait_tray_icon, wait_until};

use crate::common::{VK_ENTER, VK_ESCAPE};
use crate::quick_access_support::{
    FILE, NONE, fake_start, front, has_item, hotkey, launch, layout, open, popup, settings,
    wait_closed, wait_popup,
};

#[test]
#[ignore = "uses the real desktop"]
fn qa01_escape_and_a_second_hotkey_close_and_give_the_focus_back() {
    let Some(desk) = Desk::acquire("QA-01") else {
        return;
    };
    let Some(settings) = settings(&desk, "") else {
        return;
    };
    let (_window, other) = front();
    let app = launch(&desk, &settings, &layout(&[]));

    let popup_window = open(&desk, &app, &other);
    popup_window.press(&desk, NONE, VK_ESCAPE);
    wait_closed(&app);
    wait_until("the focus back after Esc", || other.is_foreground());

    let popup_window = open(&desk, &app, &other);
    hotkey(&desk, &popup_window.target());
    wait_closed(&app);
    wait_until("the focus back after the hotkey", || other.is_foreground());
}

#[test]
#[ignore = "uses the real desktop"]
fn qa02_the_tray_menu_opens_it_and_a_click_on_the_icon_does_not() {
    let Some(desk) = Desk::acquire("QA-02") else {
        return;
    };
    let Some(settings) = settings(&desk, "") else {
        return;
    };
    let app = launch(&desk, &settings, &layout(&[]));
    // the flyout of hidden icons opens a moment after it is asked to
    wait_tray_icon("the tray icon", "TinyToys");
    let Some(menu) = tray_menu(app.pid()) else {
        desk.skip("the tray menu did not open");
        return;
    };
    menu.item("Quick Access").invoke();
    let popup_window = wait_popup(&app);
    popup_window.press(&desk, NONE, VK_ESCAPE);
    wait_closed(&app);

    // icons of killed earlier runs can linger: the one that opens our window is ours
    let ours = tray_icons("TinyToys").into_iter().any(|icon| {
        icon.invoke();
        let asked = std::time::Instant::now();
        while app.settings_window().is_none() && asked.elapsed().as_secs() < 2 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        app.settings_window().is_some()
    });
    if !ours {
        desk.skip("UI Automation cannot click the tray icon");
        return;
    }
    assert!(popup(&app).is_none(), "the icon opened Quick Access");
}

#[test]
#[ignore = "uses the real desktop"]
fn qa03_first_run_imports_the_pins_and_the_rail_shows_the_tools_that_are_on() {
    let Some(desk) = Desk::acquire("QA-03") else {
        return;
    };
    let Some(settings) = settings(&desk, "") else {
        return;
    };
    let settings = settings.replace("[color_picker]", "[color_picker]\nenabled = false");
    let folder = tempfile::tempdir().expect("folder");
    let export = folder.path().join("start.json");
    let pins =
        r#"{"pinnedList":[{"packagedAppId":"Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"}]}"#;
    std::fs::write(&export, pins).expect("export");
    let (_window, other) = front();
    let app = e2e::App::launch_with("QA-03", &settings, fake_start(&export), |_| {});
    wait_until("the layout imported", || {
        std::fs::read_to_string(app.data_dir().join(FILE))
            .is_ok_and(|text| text.contains("WindowsCalculator"))
    });

    let popup_window = open(&desk, &app, &other);
    popup_window.element("qa-item-0-0");
    popup_window.element("qa-rail-open-converter");
    assert!(
        popup_window
            .elements_with_prefix("qa-rail-pick-color")
            .is_empty()
    );
    popup_window.press(&desk, NONE, VK_ESCAPE);
    wait_closed(&app);
}

#[test]
#[ignore = "uses the real desktop"]
fn qa04_an_action_runs_and_an_off_tool_shows_its_card() {
    let Some(desk) = Desk::acquire("QA-04") else {
        return;
    };
    let Some(settings) = settings(&desk, "") else {
        return;
    };
    let settings = settings.replace("[color_picker]", "[color_picker]\nenabled = false");
    let (_window, other) = front();
    let actions = [
        "type = \"action\"\nid = \"pick-color\"".to_owned(),
        "type = \"action\"\nid = \"open-converter\"".to_owned(),
    ];
    let app = launch(&desk, &settings, &layout(&actions));

    let popup_window = open(&desk, &app, &other);
    popup_window.type_text(&desk, "conv");
    wait_until("the filter to hide the rest", || {
        !has_item(&popup_window, "Pick a color")
    });
    popup_window.press(&desk, NONE, VK_ENTER);
    wait_closed(&app);
    wait_until("Converter open", || {
        e2e::windows_of(app.pid())
            .iter()
            .any(|window| window.title() == "Converter")
    });

    let popup_window = open(&desk, &app, &other);
    popup_window.type_text(&desk, "pick");
    wait_until("the off action selected", || {
        !has_item(&popup_window, "Open Converter")
    });
    popup_window.press(&desk, NONE, VK_ENTER);
    popup_window.element("qa-card");
    popup_window.click(&desk, "qa-card-primary");
    wait_closed(&app);
    let window = e2e::wait_for("the settings window", || app.settings_window());
    window.activate(&desk);
    // the page of the tool that is off
    window.element("pick-color");
}
