//! The rows of the right-click menu.

use slint::ComponentHandle;

use crate::library::items::Kind;
use crate::ui::{Icons, LibraryWindow, MenuItem};

/// A row of the menu.
fn entry(id: &str, label: &str, icon: slint::Image, shortcut: &str) -> MenuItem {
    MenuItem {
        id: id.into(),
        label: label.into(),
        icon,
        shortcut: shortcut.into(),
        enabled: true,
        ..MenuItem::default()
    }
}

fn separator() -> MenuItem {
    MenuItem {
        separator: true,
        ..MenuItem::default()
    }
}

/// The right-click menu of one file, or of several.
pub(super) fn menu(ui: &LibraryWindow, one: Option<Kind>) -> Vec<MenuItem> {
    let icons = ui.global::<Icons<'_>>();
    let delete = entry("delete", "Delete", icons.get_delete(), "Del");
    let Some(kind) = one else {
        return vec![
            entry("copy", "Copy files", icons.get_copy(), "Ctrl+C"),
            entry("copy-path", "Copy paths", icons.get_link(), ""),
            separator(),
            delete,
        ];
    };
    let mut rows = Vec::new();
    match kind {
        Kind::Picture => rows.push(entry("edit", "Edit", icons.get_pencil(), "Enter")),
        Kind::Video => rows.push(entry("edit", "Trim", ui.get_icon_trim(), "Enter")),
        Kind::Gif => {}
    }
    rows.push(entry("open", "Open", icons.get_open(), ""));
    rows.push(separator());
    rows.push(entry("copy", "Copy", icons.get_copy(), "Ctrl+C"));
    rows.push(entry("copy-path", "Copy path", icons.get_link(), ""));
    if kind == Kind::Picture {
        rows.push(entry("pin", "Pin to screen", icons.get_pin(), ""));
        rows.push(entry("read", "Read text", ui.get_icon_read(), ""));
    }
    rows.push(separator());
    rows.push(entry("rename", "Rename", icons.get_text_t(), "F2"));
    rows.push(entry(
        "reveal",
        "Show in folder",
        icons.get_folder_open(),
        "",
    ));
    rows.push(separator());
    rows.push(delete);
    rows
}
