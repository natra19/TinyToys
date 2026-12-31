//! What the panel and the frame show for a state, in the spec's words. Pure.

use tt_core::capture::scroll::{End, ScrollStop};

use super::state::{Phase, State};

/// Which buttons the panel has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PanelMode {
    Manual,
    Auto,
    Finishing,
    Stopped,
    Confirm,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Face {
    pub mode: PanelMode,
    pub title: &'static str,
    /// The line in the warning colour, or empty.
    pub warning: &'static str,
    pub text: String,
    /// `2,480 px`.
    pub height: String,
    /// `so far` or `kept`.
    pub label: &'static str,
    pub can_scroll: bool,
    /// The frame around the region: `Some(true)` while the match is lost.
    pub frame: Option<bool>,
}

/// `2480` as `2,480`.
pub(crate) fn grouped(number: u32) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

pub(crate) fn full_message(rows: u32) -> String {
    format!("Reached the longest picture ({} px).", grouped(rows))
}

fn stop_text(reason: ScrollStop) -> &'static str {
    match reason {
        ScrollStop::Requested => "Scroll the page yourself, at a steady pace.",
        ScrollStop::PointerMoved => "The mouse moved, so scrolling stopped. The picture is kept.",
        ScrollStop::FocusLost => {
            "Another window took the keyboard, so scrolling stopped. The picture is kept."
        }
        ScrollStop::Elevated => {
            "This app runs as administrator, so TinyToys can\u{2019}t scroll it. Scroll it \
             yourself."
        }
        ScrollStop::Covered => {
            "Another window covers the page, so scrolling stopped. The picture is kept."
        }
        ScrollStop::InputFailed => "Windows did not take the scroll input. Scroll it yourself.",
        ScrollStop::WheelElsewhere => {
            "Turn on \"Scroll inactive windows when hovering over them\" in Windows\u{2019} \
             mouse settings, or scroll yourself."
        }
        ScrollStop::NoMovement => "This app doesn\u{2019}t scroll this way. Scroll it yourself.",
    }
}

fn end_text(end: End) -> &'static str {
    match end {
        End::TargetClosed => "The window closed. The part captured before is kept.",
        End::DisplayChanged => "The display changed. The part captured before is kept.",
        End::SourceFailed | End::Failed => {
            "The screen could no longer be read. The part captured before is kept."
        }
        End::TimeLimit => {
            "Automatic scrolling ran for 10 minutes and stopped. The picture is kept."
        }
        End::Locked => "The PC was locked or went to sleep. The part captured before is kept.",
        End::TargetChanged
        | End::LostMatch
        | End::Done
        | End::Cancelled
        | End::EndReached
        | End::Full => "The page changed while scrolling. The part above the change is complete.",
    }
}

impl State {
    pub(crate) fn face(&self) -> Face {
        let mut face = Face {
            mode: PanelMode::Manual,
            title: "Scrolling capture",
            warning: "",
            text: String::new(),
            height: format!("{} px", grouped(self.rows)),
            label: "so far",
            can_scroll: !self.elevated,
            frame: Some(self.lost),
        };
        match self.phase {
            Phase::Running { auto } => {
                if auto {
                    face.mode = PanelMode::Auto;
                    face.title = "Scrolling for you";
                }
                if self.lost {
                    face.warning = "Match lost.";
                }
                // Why it stopped goes first: what covers the page also loses the match.
                let stopped = self.note.filter(|_| !auto);
                let text = if let Some(reason) = stopped {
                    stop_text(reason)
                } else if self.lost {
                    "Scroll back up a little."
                } else if auto && self.held {
                    "Paused while a key is held."
                } else if auto {
                    "Keep the mouse still. Scrolling stops at the end of the page."
                } else if self.elevated {
                    stop_text(ScrollStop::Elevated)
                } else {
                    stop_text(ScrollStop::Requested)
                };
                face.text = text.to_owned();
            }
            Phase::Finishing(_) => {
                face.mode = PanelMode::Finishing;
                face.text = "Putting the picture together\u{2026}".to_owned();
            }
            Phase::Stopped(end) => {
                face.mode = PanelMode::Stopped;
                face.title = "Capture stopped";
                face.text = end_text(end).to_owned();
                face.label = "kept";
                if end == End::DisplayChanged {
                    face.frame = None;
                } else {
                    face.frame = Some(false);
                }
            }
        }
        if self.confirm {
            face.mode = PanelMode::Confirm;
            face.warning = "";
            face.text = format!("Discard {}?", face.height);
        }
        face
    }
}
