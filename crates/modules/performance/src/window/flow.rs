//! What is drawn over the window, and the steps of ending processes: ask the engine, show the
//! dialog only for its answer, confirm only from that dialog.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::engine::EndRequest;
use crate::format::{CANCEL, CLOSE, Dialog, OPEN_TASK_MANAGER};
use crate::list::RowId;
use crate::rules::Refusal;
use crate::ui::OverlayData;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EndKind {
    Task,
    Group,
    Tree,
}

impl EndKind {
    fn confirm_text(self) -> &'static str {
        match self {
            Self::Task => "End task",
            Self::Group => "End all",
            Self::Tree => "End tree",
        }
    }
}

/// An end that was asked for.
#[derive(Clone, Debug)]
pub(crate) struct Asked {
    pub(crate) request: EndRequest,
    pub(crate) kind: EndKind,
    pub(crate) name: String,
}

#[derive(Default)]
pub(crate) enum Overlay {
    #[default]
    None,
    Menu(RowId),
    /// The dialog that ends `asked` when confirmed.
    Confirm(Asked),
    /// Why something cannot be done.
    Refused {
        task_manager: bool,
    },
}

#[derive(Default)]
pub(crate) struct Flow {
    pub(crate) overlay: Overlay,
    /// Asked of the engine, not answered yet.
    pub(crate) pending: Option<Asked>,
    /// Confirmed and not finished: the name for the result message.
    pub(crate) ending: HashMap<EndRequest, String>,
}

/// Unique for the whole process, so that an answer for a window closed before matches nothing.
pub(crate) fn next_request() -> EndRequest {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Flow {
    pub(crate) fn open(&self) -> bool {
        !matches!(self.overlay, Overlay::None)
    }

    /// The request the engine holds handles for, taken away.
    pub(crate) fn drop_end(&mut self) -> Option<EndRequest> {
        let pending = self.pending.take().map(|a| a.request);
        match std::mem::take(&mut self.overlay) {
            Overlay::Confirm(asked) => Some(asked.request),
            other => {
                self.overlay = other;
                pending
            }
        }
    }

    /// The request this answer is for, if it is the one waited for.
    pub(crate) fn answered(&mut self, request: EndRequest) -> Option<Asked> {
        if self.pending.as_ref().is_some_and(|a| a.request == request) {
            return self.pending.take();
        }
        if matches!(&self.overlay, Overlay::Confirm(a) if a.request == request)
            && let Overlay::Confirm(asked) = std::mem::take(&mut self.overlay)
        {
            return Some(asked);
        }
        None
    }
}

fn fill(
    data: &OverlayData<'_>,
    title: &str,
    body: &str,
    confirm: &str,
    primary: &str,
    cancel: &str,
) {
    data.set_title(title.into());
    data.set_body(body.into());
    data.set_confirm_text(confirm.into());
    data.set_primary_text(primary.into());
    data.set_cancel_text(cancel.into());
    data.set_menu_open(false);
    data.set_dialog_open(true);
}

pub(crate) fn show_confirm(data: &OverlayData<'_>, kind: EndKind, dialog: &Dialog) {
    let body = dialog.body.join("\n");
    fill(data, &dialog.title, &body, kind.confirm_text(), "", CANCEL);
}

/// Returns the overlay for the dialog shown.
pub(crate) fn show_refused(data: &OverlayData<'_>, name: &str, refusal: Refusal) -> Overlay {
    let task_manager = refusal == Refusal::NoAccess;
    let primary = if task_manager { OPEN_TASK_MANAGER } else { "" };
    let title = format!("Can't end {name}");
    fill(data, &title, &refusal.reason(), "", primary, CLOSE);
    Overlay::Refused { task_manager }
}

/// Takes the dialog and the menu off the screen.
pub(crate) fn hide(data: &OverlayData<'_>) {
    data.set_menu_open(false);
    data.set_dialog_open(false);
}
