//! The cards: a tool that is off, a missing target, and the windows of a running app.

use tt_core::ModuleId;
use tt_core::quick_access::{ItemRef, text};
use tt_win::shell_items::ShellTarget;

use super::State;
use crate::desktop::RunningWindow;
use crate::host::ToolState;

#[derive(Clone)]
pub(crate) enum Card {
    ToolOff {
        at: ItemRef,
        module: ModuleId,
    },
    Missing {
        at: ItemRef,
    },
    Windows {
        name: String,
        target: ShellTarget,
        /// The pin, when the app is one.
        at: Option<ItemRef>,
        windows: Vec<RunningWindow>,
    },
    DeleteFolder {
        group: usize,
    },
    ClearRecent,
    TurnOffRecent,
}

/// What a card shows. An empty button label means no such button.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct CardText {
    pub title: String,
    pub body: String,
    pub primary: String,
    pub remove: String,
    /// Title and whether it is minimized.
    pub windows: Vec<(String, bool)>,
}

impl State {
    /// `writable` says whether the layout may be edited.
    pub(crate) fn card_text(&self, writable: bool) -> Option<CardText> {
        let name = |at: ItemRef| self.item(at).map(|item| item.display_name().to_owned());
        Some(match self.card.as_ref()? {
            Card::ToolOff { at, module } => {
                let failed = self.tool(*module) == ToolState::Failed;
                let (title, body) = text::tool_off_card(*module, &name(*at)?, failed);
                CardText {
                    title,
                    body,
                    primary: text::open_tool_page(*module),
                    ..CardText::default()
                }
            }
            Card::Missing { at } => {
                let label = |text: &str| {
                    if writable {
                        text.to_owned()
                    } else {
                        String::new()
                    }
                };
                CardText {
                    title: text::missing_title(&name(*at)?),
                    body: text::MISSING_BODY.to_owned(),
                    primary: label("Locate"),
                    remove: label("Remove"),
                    windows: Vec::new(),
                }
            }
            Card::DeleteFolder { group } => {
                let group = self.board().groups.get(*group)?;
                let pins = group.items.len();
                CardText {
                    title: text::delete_folder_title(pins),
                    body: if pins == 0 {
                        String::new()
                    } else {
                        text::DELETE_FOLDER_BODY.to_owned()
                    },
                    primary: if pins == 0 {
                        "Delete group".to_owned()
                    } else {
                        "Delete group and pins".to_owned()
                    },
                    ..CardText::default()
                }
            }
            Card::ClearRecent => CardText {
                title: text::RECENT_CLEAR_TITLE.to_owned(),
                body: text::RECENT_CLEAR_BODY.to_owned(),
                primary: "Clear".to_owned(),
                ..CardText::default()
            },
            Card::TurnOffRecent => CardText {
                title: text::RECENT_TURN_OFF_TITLE.to_owned(),
                body: text::RECENT_TURN_OFF_BODY.to_owned(),
                primary: "Turn off".to_owned(),
                ..CardText::default()
            },
            Card::Windows { name, windows, .. } => CardText {
                title: text::windows_title(name, windows.len()),
                primary: "New window".to_owned(),
                windows: windows
                    .iter()
                    .map(|window| (window.title.clone(), window.minimized))
                    .collect(),
                ..CardText::default()
            },
        })
    }
}
