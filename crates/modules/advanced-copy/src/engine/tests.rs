//! The state machine against a fake desktop.

mod copy;
mod desktop;
mod fake;
mod keys;
mod paste;
mod popup;
mod review;
mod waiting;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tempfile::TempDir;

use super::convert::Converter;
use super::{Engine, Event, Options, Status};
use crate::popup_events::PopupUpdate;
use fake::Fake;

pub(super) struct Rig {
    pub(super) engine: Engine<Fake>,
    events: Arc<Mutex<Vec<Event>>>,
    pub(super) temp: TempDir,
}

impl Rig {
    pub(super) fn new() -> Self {
        Self::with_converter(Converter::default())
    }

    pub(super) fn with_converter(converter: Converter) -> Self {
        let events: Arc<Mutex<Vec<Event>>> = Arc::default();
        let sink = events.clone();
        let temp = tempfile::tempdir().expect("temp dir");
        let engine = Engine::new(
            Fake::default(),
            temp.path().to_path_buf(),
            converter,
            move |event| sink.lock().expect("events").push(event),
        );
        Self {
            engine,
            events,
            temp,
        }
    }

    pub(super) fn notices(&self) -> Vec<String> {
        let events = self.events.lock().expect("events");
        events
            .iter()
            .filter_map(|event| match event {
                Event::Notice(text) => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    pub(super) fn status(&self) -> Status {
        let events = self.events.lock().expect("events");
        events
            .iter()
            .rev()
            .find_map(|event| match event {
                Event::Status(status) => Some(*status),
                _ => None,
            })
            .unwrap_or_default()
    }

    pub(super) fn take_events(&self) -> Vec<Event> {
        std::mem::take(&mut self.events.lock().expect("events"))
    }
}

/// What the popup says the clipboard holds.
pub(super) fn source(event: &Event) -> Option<String> {
    match event {
        Event::Popup(PopupUpdate::Open(current)) => Some(current.source.clone()),
        _ => None,
    }
}

pub(super) fn options() -> Options {
    Options {
        restore: true,
        restore_delay: Duration::from_millis(500),
        copy_timeout: Duration::from_millis(1000),
        separator: "\r\n".to_owned(),
    }
}
