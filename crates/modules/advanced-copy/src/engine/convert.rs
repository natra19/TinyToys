//! A conversion runs on a thread of its own and is given up after a time limit. An abandoned
//! one finishes on its own (the converters bound their work); only a few may be outstanding,
//! so that they cannot pile up.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use tt_core::convert::{ConvertError, FileKind, Format, Input, Output, convert};
use tt_win::clipboard::{Content, ImageData};
use tt_win::clipboard_history::HistoryContent;

pub(crate) const TIME_LIMIT: Duration = Duration::from_secs(5);
const MAX_RUNNING: usize = 2;

/// What is converted: a copy, so that the conversion can outlive the run.
#[derive(Default)]
pub(crate) struct Source {
    pub(crate) text: Option<String>,
    pub(crate) html: Option<Vec<u8>>,
    pub(crate) png: Option<Vec<u8>>,
    pub(crate) dib: Option<Vec<u8>>,
    pub(crate) private: bool,
}

impl Source {
    pub(crate) fn of_clipboard(content: &Content) -> Self {
        let image = content.image.as_ref();
        Self {
            text: content.text.clone(),
            html: content.html.clone(),
            png: image.and_then(|image| image.png.clone()),
            dib: image.and_then(|image| image.dib.clone()),
            private: content.privacy.is_private(),
        }
    }

    pub(crate) fn of_history(content: &HistoryContent) -> Self {
        Self {
            text: content.text.clone(),
            html: content.html.as_ref().map(|html| html.clone().into_bytes()),
            png: content.bitmap.clone(),
            dib: None,
            private: false,
        }
    }

    pub(crate) fn input(&self) -> Input<'_> {
        Input {
            text: self.text.as_deref(),
            html: self.html.as_deref(),
            has_image: self.png.is_some() || self.dib.is_some(),
            private: self.private,
        }
    }
}

/// What goes on the clipboard, or into a file first.
pub(crate) enum Converted {
    Text(String),
    File(FileKind, Vec<u8>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    NotAvailable,
    TooLarge,
    Failed,
}

type Work = dyn Fn(Format, Source) -> Result<Converted, Failure> + Send + Sync;

pub(crate) struct Converter {
    limit: Duration,
    work: Arc<Work>,
    running: Arc<AtomicUsize>,
}

impl Default for Converter {
    fn default() -> Self {
        Self::new(TIME_LIMIT, run)
    }
}

impl Converter {
    pub(crate) fn new(
        limit: Duration,
        work: impl Fn(Format, Source) -> Result<Converted, Failure> + Send + Sync + 'static,
    ) -> Self {
        Self {
            limit,
            work: Arc::new(work),
            running: Arc::default(),
        }
    }

    pub(crate) fn convert(&self, format: Format, source: Source) -> Result<Converted, Failure> {
        if self.running.load(Ordering::SeqCst) >= MAX_RUNNING {
            tracing::warn!("earlier conversions are still running");
            return Err(Failure::Failed);
        }
        let (sender, receiver) = mpsc::sync_channel(1);
        let (work, running) = (self.work.clone(), self.running.clone());
        running.fetch_add(1, Ordering::SeqCst);
        let spawned = thread::Builder::new()
            .name("tt-convert".into())
            .spawn(move || {
                let result =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(format, source)));
                // counted down first, so that the next conversion is not refused
                running.fetch_sub(1, Ordering::SeqCst);
                // nobody listens after the time limit
                let _ = sender.send(result.unwrap_or(Err(Failure::Failed)));
            });
        if spawned.is_err() {
            self.running.fetch_sub(1, Ordering::SeqCst);
            return Err(Failure::Failed);
        }
        receiver.recv_timeout(self.limit).unwrap_or_else(|_| {
            tracing::warn!(?format, "conversion given up");
            Err(Failure::Failed)
        })
    }
}

fn run(format: Format, source: Source) -> Result<Converted, Failure> {
    let output = convert(format, &source.input()).map_err(|error| match error {
        ConvertError::NotAvailable => Failure::NotAvailable,
        ConvertError::TooLarge => Failure::TooLarge,
        ConvertError::TooComplex => Failure::Failed,
    })?;
    Ok(match output {
        Output::Text(text) => Converted::Text(text),
        Output::File { kind, contents } => Converted::File(kind, contents),
        Output::ImageFile => {
            let image = ImageData {
                png: source.png,
                dib: source.dib,
            };
            let png = image.to_png().map_err(|_| Failure::Failed)?;
            Converted::File(FileKind::Png, png)
        }
    })
}
