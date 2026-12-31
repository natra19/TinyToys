//! Confirmation and refusal dialogs.

use crate::rules::Refusal;

pub const CANCEL: &str = "Cancel";
pub const CLOSE: &str = "Close";
pub const OPEN_TASK_MANAGER: &str = "Open Windows Task Manager";

const UNSAVED: &str = "Unsaved work in this app will be lost.";
const EXPLORER: &str = "The taskbar and desktop will close. Windows may restart them.";
const MAX_NAMES: usize = 6;

/// One process a dialog is about.
#[derive(Clone, Copy, Debug)]
pub struct Target<'a> {
    pub name: &'a str,
    /// The image name, to recognise Explorer.
    pub image: &'a str,
    pub pid: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dialog {
    pub title: String,
    /// One paragraph or list line each.
    pub body: Vec<String>,
}

/// End task on one process, or on the members of a group. `targets` is not empty.
pub fn end_dialog(targets: &[Target<'_>]) -> Dialog {
    let name = targets.first().map_or("", |target| target.name);
    let subject = match targets {
        [only] => format!("{name} (PID {})", only.pid),
        _ => format!("{name}: {}", processes(targets.len())),
    };
    dialog(format!("End {name}?"), vec![subject], targets)
}

/// End process tree; `targets` holds the root first.
pub fn end_tree_dialog(targets: &[Target<'_>]) -> Dialog {
    let (name, pid) = targets
        .first()
        .map_or(("", 0), |target| (target.name, target.pid));
    let mut body = vec![format!(
        "{name} (PID {pid}) and its descendants: {}",
        processes(targets.len())
    )];
    body.extend(
        targets
            .iter()
            .take(MAX_NAMES)
            .map(|target| format!("{} (PID {})", target.name, target.pid)),
    );
    if targets.len() > MAX_NAMES {
        body.push(format!("and {} more", targets.len() - MAX_NAMES));
    }
    dialog(format!("End the process tree of {name}?"), body, targets)
}

/// An action chosen by key that the rules refuse for lack of rights.
pub fn no_access_dialog(name: &str) -> Dialog {
    Dialog {
        title: format!("Can't end {name}"),
        body: vec![Refusal::NoAccess.reason()],
    }
}

fn dialog(title: String, mut body: Vec<String>, targets: &[Target<'_>]) -> Dialog {
    body.push(UNSAVED.to_owned());
    if targets
        .iter()
        .any(|target| target.image.eq_ignore_ascii_case("explorer.exe"))
    {
        body.push(EXPLORER.to_owned());
    }
    Dialog { title, body }
}

fn processes(count: usize) -> String {
    let noun = if count == 1 { "process" } else { "processes" };
    format!("{count} {noun}")
}
