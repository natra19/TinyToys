//! The "Change" button of a folder row: the Windows folder picker.

use std::path::PathBuf;

use slint::{ComponentHandle, Weak};

use crate::ui::MainWindow;

/// Shows the picker over the window. `chosen` runs on the UI thread with the folder; a
/// cancelled dialog, or a window closed meanwhile, changes nothing.
pub(super) fn choose(window: &Weak<MainWindow>, chosen: fn(&MainWindow, &str)) {
    let Some(shown) = window.upgrade() else {
        return;
    };
    let owner = crate::window::native_handle(shown.window()).unwrap_or(0);
    let weak = window.clone();
    let dialog = tt_win::file_dialog::open_folder(owner, move |answer| match answer {
        Ok(Some(path)) => deliver(&weak, path, chosen),
        Ok(None) => {}
        Err(error) => tracing::warn!(%error, "the folder dialog failed"),
    });
    if let Err(error) = dialog {
        tracing::warn!(%error, "no folder dialog");
    }
}

fn deliver(window: &Weak<MainWindow>, path: PathBuf, chosen: fn(&MainWindow, &str)) {
    // the settings file is text
    let Ok(path) = path.into_os_string().into_string() else {
        tracing::warn!("the chosen folder has a name that cannot be stored");
        return;
    };
    if let Err(error) = window.upgrade_in_event_loop(move |window| chosen(&window, &path)) {
        tracing::warn!(%error, "the chosen folder was not saved");
    }
}
