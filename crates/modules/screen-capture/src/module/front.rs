//! Which window `Capture active window` means. Pure.

/// The window in the foreground.
#[derive(Clone, Copy, Debug)]
pub(super) struct Front<'a> {
    pub(super) window: isize,
    pub(super) class: &'a str,
    /// One of TinyToys' own.
    pub(super) ours: bool,
    pub(super) visible: bool,
}

fn desktop(class: &str) -> bool {
    matches!(class, "Progman" | "WorkerW")
}

pub(super) fn taskbar(class: &str) -> bool {
    matches!(class, "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
}

/// A shortcut means the window in front. From a menu (`menu`: the tray or Quick Access) it
/// means the one that was there before, which `behind` finds: the menu itself, TinyToys or the
/// taskbar is in front then. `None` where there is no window to take.
pub(super) fn pick(
    front: Option<Front<'_>>,
    menu: bool,
    behind: impl FnOnce() -> Option<isize>,
) -> Option<isize> {
    let Some(front) = front else {
        return if menu { behind() } else { None };
    };
    if desktop(front.class) {
        None
    } else if taskbar(front.class) {
        if menu { behind() } else { None }
    } else if front.ours && (menu || !front.visible) {
        behind()
    } else {
        Some(front.window)
    }
}

#[cfg(test)]
mod tests;
