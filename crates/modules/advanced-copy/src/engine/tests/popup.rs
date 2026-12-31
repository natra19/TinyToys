use tt_core::convert::Format;
use tt_win::clipboard::Retention;
use tt_win::clipboard_history::HistoryError;

use super::super::{Event, PasteSource, PopupGuard, messages};
use super::fake::{Clip, Step};
use super::{Rig, options};
use crate::popup::{Current, HistoryState, PreviewTarget};
use crate::popup_events::PopupUpdate;

const TARGET: Option<u8> = Some(1);

fn guard() -> PopupGuard {
    PopupGuard::default()
}

fn rig(clip: Clip) -> Rig {
    let mut rig = Rig::new();
    rig.engine.desktop.clip = clip;
    rig
}

fn updates(rig: &Rig) -> Vec<PopupUpdate> {
    rig.take_events()
        .into_iter()
        .filter_map(|event| match event {
            Event::Popup(update) => Some(update),
            _ => None,
        })
        .collect()
}

fn open(rig: &mut Rig) -> Box<Current> {
    rig.engine.open_popup(TARGET, &options());
    match updates(rig).pop() {
        Some(PopupUpdate::Open(current)) => current,
        _ => panic!("no popup"),
    }
}

#[test]
fn the_popup_lists_the_formats_and_warns() {
    let mut rig = rig(Clip {
        unfaithful: true,
        ..Clip::text("a\nb")
    });
    let current = open(&mut rig);
    assert_eq!(current.source, "Text, 3 characters");
    assert!(current.formats.contains(&Format::NoLineBreaks));
    assert!(current.cannot_restore && !current.private);
    assert_eq!(current.message, None);
    assert_eq!(rig.engine.desktop.sequence, 10);
}

#[test]
fn an_empty_clipboard_opens_the_popup_with_the_message() {
    let current = open(&mut rig(Clip::default()));
    assert_eq!(current.message.as_deref(), Some(messages::EMPTY));
    assert!(current.formats.is_empty());
}

#[test]
fn an_unfaithful_original_is_replaced_when_chosen() {
    let mut rig = rig(Clip {
        unfaithful: true,
        ..Clip::text("a")
    });
    open(&mut rig);
    let choice = PasteSource::Current(Format::PlainText);
    rig.engine.paste_from_popup(choice, guard(), &options());
    assert_eq!(rig.engine.desktop.count(Step::Restore), 0);
}

#[test]
fn a_popup_paste_closes_the_popup_before_writing() {
    let mut rig = rig(Clip::text("a"));
    open(&mut rig);
    rig.engine.desktop.steps.clear();
    let choice = PasteSource::Current(Format::PlainText);
    rig.engine.paste_from_popup(choice, guard(), &options());
    let steps = &rig.engine.desktop.steps;
    assert_eq!(
        steps[..3],
        [
            Step::Activate,
            Step::Activate,
            Step::Write(Retention::Temporary)
        ]
    );
    assert!(
        rig.take_events()
            .iter()
            .any(|e| matches!(e, Event::ClosePopup))
    );
}

#[test]
fn private_content_is_not_previewed() {
    let mut rig = rig(Clip {
        private: true,
        ..Clip::text("secret")
    });
    let current = open(&mut rig);
    assert!(current.private);
    assert!(!current.formats.contains(&Format::TextFile));
    rig.engine
        .preview(PreviewTarget::Current(Format::PlainText));
    assert!(updates(&rig).is_empty());
}

#[test]
fn a_preview_shows_the_converted_text() {
    let mut rig = rig(Clip::text("a\r\nb"));
    open(&mut rig);
    rig.engine
        .preview(PreviewTarget::Current(Format::NoLineBreaks));
    match updates(&rig).pop() {
        Some(PopupUpdate::Preview(_, text)) => assert_eq!(text.as_deref(), Ok("a b")),
        _ => panic!("no preview"),
    }
}

fn with_history(fault: Option<fn() -> HistoryError>) -> Rig {
    let mut rig = rig(Clip::text("now"));
    rig.engine.desktop.history = vec![(
        "old".to_owned(),
        Clip {
            html: Some("<i>old</i>".to_owned()),
            ..Clip::text("old")
        },
    )];
    rig.engine.desktop.history_fault = fault;
    open(&mut rig);
    rig
}

fn item(format: Option<Format>) -> PasteSource {
    PasteSource::History {
        id: "old".to_owned(),
        format,
    }
}

#[test]
fn an_item_pasted_as_it_was_brings_every_format_and_the_markers() {
    let mut rig = with_history(None);
    let mut options = options();
    options.restore = false;
    rig.engine.paste_from_popup(item(None), guard(), &options);
    assert_eq!(rig.engine.desktop.clip.extra, ["html"]);
    assert_eq!(
        rig.engine.desktop.count(Step::Write(Retention::Temporary)),
        1
    );
}

#[test]
fn an_item_can_be_converted_and_the_clipboard_comes_back() {
    let mut rig = with_history(None);
    rig.engine
        .paste_from_popup(item(Some(Format::Markdown)), guard(), &options());
    assert_eq!(rig.engine.desktop.clip, Clip::text("now"));
    assert!(rig.notices().is_empty());
}

#[test]
fn a_removed_item_keeps_the_popup() {
    let mut rig = with_history(None);
    rig.engine.desktop.history.clear();
    rig.engine.paste_from_popup(item(None), guard(), &options());
    assert!(matches!(
        updates(&rig).pop(),
        Some(PopupUpdate::ItemRemoved(_))
    ));
    // the session is still there for another choice
    let choice = PasteSource::Current(Format::PlainText);
    rig.engine.paste_from_popup(choice, guard(), &options());
    assert_eq!(
        rig.engine
            .desktop
            .count(Step::Send(super::super::desktop::Chord::Paste)),
        1
    );
}

#[test]
fn history_off_or_denied_is_reported_to_the_view() {
    for (fault, off) in [
        ((|| HistoryError::Disabled) as fn() -> HistoryError, true),
        (|| HistoryError::Denied, false),
    ] {
        let mut rig = with_history(Some(fault));
        rig.engine.history();
        let state = updates(&rig).pop();
        match state {
            Some(PopupUpdate::History(HistoryState::Off)) => assert!(off),
            Some(PopupUpdate::History(HistoryState::Unreadable)) => assert!(!off),
            _ => panic!("no history state"),
        }
    }
}

#[test]
fn a_failed_read_of_one_item_names_the_item() {
    for (fault, expected) in [
        (
            (|| HistoryError::Removed) as fn() -> HistoryError,
            "removed",
        ),
        (|| HistoryError::Disabled, "off"),
        (|| HistoryError::Denied, "unreadable"),
    ] {
        let mut rig = with_history(Some(fault));
        open(&mut rig);
        rig.engine.item_formats("old");
        rig.engine.preview(PreviewTarget::Item {
            id: "old".into(),
            format: None,
        });
        let failures = updates(&rig);
        assert_eq!(failures.len(), 2);
        for update in failures {
            let PopupUpdate::ItemFailed(id, history) = update else {
                panic!("not said to be about the item");
            };
            let seen = match history {
                None => "removed",
                Some(HistoryState::Off) => "off",
                Some(HistoryState::Unreadable) => "unreadable",
                Some(_) => "other",
            };
            assert_eq!((id.as_str(), seen), ("old", expected));
        }
    }
}

#[test]
fn the_history_lists_rows_and_item_formats() {
    let mut rig = with_history(None);
    rig.engine.history();
    match updates(&rig).pop() {
        Some(PopupUpdate::History(HistoryState::Items(rows))) => {
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].preview, "old");
        }
        _ => panic!("no rows"),
    }
    rig.engine.item_formats("old");
    match updates(&rig).pop() {
        Some(PopupUpdate::ItemFormats(_, formats)) => {
            assert!(formats.contains(&Format::Markdown));
        }
        _ => panic!("no formats"),
    }
}

#[test]
fn a_closed_popup_drops_the_session() {
    let mut rig = rig(Clip::text("a"));
    open(&mut rig);
    rig.engine.close_popup();
    let choice = PasteSource::Current(Format::PlainText);
    rig.engine.paste_from_popup(choice, guard(), &options());
    assert_eq!(rig.engine.desktop.sequence, 10);
}
