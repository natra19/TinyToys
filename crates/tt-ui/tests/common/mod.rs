//! The models of the overlay fixture, shared by the behaviour and the render tests.

use slint::{ModelRc, SharedString, VecModel};

use crate::ui::{MenuItem, MenuSubItem};

pub fn model<T: Clone + 'static>(rows: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(rows))
}

pub fn item(id: &str, label: &str) -> MenuItem {
    MenuItem {
        id: id.into(),
        label: label.into(),
        enabled: true,
        ..MenuItem::default()
    }
}

pub fn separator() -> MenuItem {
    MenuItem {
        separator: true,
        ..MenuItem::default()
    }
}

/// The process menu: a disabled item with a reason, a submenu, a checkable item.
pub fn process_menu() -> Vec<MenuItem> {
    let priorities = ["Low", "Below normal", "Normal", "Above normal", "High"];
    let children = priorities
        .iter()
        .map(|name| MenuSubItem {
            id: SharedString::from(format!("prio-{}", name.to_lowercase())),
            label: (*name).into(),
            checkable: true,
            checked: *name == "Normal",
            enabled: *name != "High",
            reason: if *name == "High" {
                "Windows refused this priority."
            } else {
                ""
            }
            .into(),
        })
        .collect();
    vec![
        MenuItem {
            shortcut: "Del".into(),
            ..item("end", "End task")
        },
        MenuItem {
            shortcut: "Shift+Del".into(),
            enabled: false,
            reason: "A group has no single process tree.".into(),
            ..item("tree", "End process tree")
        },
        separator(),
        MenuItem {
            children: model(children),
            ..item("priority", "Set priority")
        },
        MenuItem {
            checkable: true,
            checked: true,
            ..item("eco", "Efficiency mode")
        },
        separator(),
        item("copy", "Copy"),
    ]
}
