//! QA-06: editing the layout, and that it is the same after a restart.

use std::fs;

use e2e::{Desk, wait_until};
use tt_win::input::Modifiers;

use crate::common::{VK_ENTER, VK_ESCAPE, f_key};
use crate::quick_access_support::{FILE, NONE, front, launch, layout, open, settings, wait_closed};

const VK_RIGHT: u16 = 0x27;
const CTRL: Modifiers = Modifiers {
    ctrl: true,
    alt: false,
    shift: false,
    win: false,
};

#[test]
#[ignore = "uses the real desktop"]
fn qa06_edits_are_saved_and_survive_a_restart() {
    let Some(desk) = Desk::acquire("QA-06") else {
        return;
    };
    let Some(settings) = settings(&desk, "") else {
        return;
    };
    let pinned = [
        "type = \"action\"\nid = \"pick-color\"".to_owned(),
        "type = \"action\"\nid = \"new-note\"".to_owned(),
    ];
    let (_window, other) = front();
    let mut app = launch(&desk, &settings, &layout(&pinned));
    let file = app.data_dir().join(FILE);
    let saved = |part: &str| fs::read_to_string(&file).is_ok_and(|text| text.contains(part));

    let popup = open(&desk, &app, &other);
    popup.click(&desk, "qa-add");
    popup.click(&desk, "qa-menu-tool");
    popup.type_text(&desk, "Open Converter");
    popup.press(&desk, NONE, VK_ENTER);
    wait_until("the action saved", || saved("open-converter"));
    popup.press(&desk, NONE, VK_ESCAPE);

    popup.press(&desk, CTRL, VK_RIGHT);
    wait_until("the pins reordered", || {
        let text = fs::read_to_string(&file).unwrap_or_default();
        text.find("new-note") < text.find("pick-color")
    });

    // the selected pin and its neighbour become a group
    popup.press(&desk, CTRL, u16::from(b'G'));
    popup.press(&desk, NONE, VK_RIGHT);
    popup.press(&desk, NONE, VK_ENTER);
    popup.element("qa-rename");
    popup.type_text(&desk, "Trips");
    popup.press(&desk, NONE, VK_ENTER);
    wait_until("the new group saved", || saved("\"Trips\""));

    popup.press(&desk, NONE, f_key(2));
    popup.element("qa-rename");
    popup.type_text(&desk, "Units");
    popup.press(&desk, NONE, VK_ENTER);
    wait_until("the name saved", || saved("\"Units\""));

    popup.press(&desk, NONE, VK_ENTER);
    popup.click(&desk, "qa-folder-more");
    popup.click(&desk, "qa-menu-color");
    popup.click(&desk, "qa-menu-color-plum");
    wait_until("the colour saved", || saved("\"plum\""));
    popup.click(&desk, "qa-folder-more");
    popup.click(&desk, "qa-menu-delete");
    popup.click(&desk, "qa-card-primary");
    wait_until("the group gone", || !saved("\"Units\""));
    popup.click(&desk, "qa-undo");
    wait_until("the group back", || saved("\"Units\""));

    popup.press(&desk, NONE, VK_ESCAPE);
    wait_closed(&app);
    let before = fs::read_to_string(&file).expect("layout");

    app.restart();
    let popup = open(&desk, &app, &other);
    assert!(
        popup
            .elements_with_prefix("qa-group-")
            .iter()
            .any(|group| group.name().contains("Units")),
        "the board after a restart"
    );
    popup.press(&desk, NONE, VK_ESCAPE);
    wait_closed(&app);
    assert_eq!(fs::read_to_string(&file).expect("layout"), before);
}
