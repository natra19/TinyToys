//! Data and callbacks of `ui/pages/quick-access.slint`.

use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use slint::ComponentHandle;
use tt_core::Settings;

use crate::app::App;
use crate::shell::ShellAction;
use crate::ui::{MainWindow, QuickAccessState};

const LAYOUT_FILE: &str = "quick-access.toml";
const NOT_SAVED: &str = "Couldn't save your layout.";

pub(super) fn wire(window: &MainWindow, app: &Rc<App>) {
    let state = window.global::<QuickAccessState>();
    let weak = Rc::downgrade(app);
    state.on_set_enabled(move |on| {
        if let Some(app) = weak.upgrade() {
            app.change(move |controller| {
                controller.cancel_recording();
                controller.set_shell_enabled(ShellAction::QuickAccess, on);
            });
        }
    });
    let weak = Rc::downgrade(app);
    state.on_set_show_tools(move |on| {
        if let Some(app) = weak.upgrade() {
            app.change(move |controller| {
                controller.edit(move |settings| settings.quick_access.show_tools = on);
            });
        }
    });
    let weak = Rc::downgrade(app);
    state.on_set_recent(move |on| {
        if let Some(app) = weak.upgrade() {
            app.set_quick_access_recent(on);
        }
    });
    let weak = Rc::downgrade(app);
    state.on_import_start(move || {
        if let Some(app) = weak.upgrade() {
            app.import_into_quick_access();
        }
    });
    let weak = Rc::downgrade(app);
    let shown = window.as_weak();
    state.on_restore_layout(move || {
        let (Some(app), Some(window)) = (weak.upgrade(), shown.upgrade()) else {
            return;
        };
        let error = match restore_default_layout(app.data_folder(), SystemTime::now()) {
            Ok(_) => {
                app.remake_quick_access_layout();
                ""
            }
            Err(error) => {
                tracing::error!(kind = ?error.kind(), "layout not restored");
                NOT_SAVED
            }
        };
        window.global::<QuickAccessState>().set_error(error.into());
    });
}

pub(crate) fn refresh(window: &MainWindow, settings: &Settings) {
    let state = window.global::<QuickAccessState>();
    state.set_enabled(settings.quick_access.enabled);
    state.set_show_tools(settings.quick_access.show_tools);
    state.set_recent(settings.quick_access.recent_enabled);
}

/// Puts the layout file in `folder` aside as `quick-access.toml.bak-<seconds>`, so that the
/// layout is made from Start again. Returns the new name, or `None` when there is no file.
fn restore_default_layout(folder: &Path, now: SystemTime) -> io::Result<Option<PathBuf>> {
    let seconds = now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let name = format!("{LAYOUT_FILE}.bak-{seconds}");
    let mut backup = folder.join(&name);
    let mut copy = 1_u32;
    // an earlier backup is never overwritten
    while backup.try_exists()? {
        backup = folder.join(format!("{name}-{copy}"));
        copy += 1;
    }
    match std::fs::rename(folder.join(LAYOUT_FILE), &backup) {
        Ok(()) => Ok(Some(backup)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests;
