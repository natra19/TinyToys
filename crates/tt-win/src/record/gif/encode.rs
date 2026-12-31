//! The temporary file into a GIF.

use std::borrow::Cow;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::Duration;

use gif::{DisposalMethod, Encoder, EncodingError, Frame, Repeat};
use tt_core::capture::gif::{MIN_DELAY, delay, frame};

use super::GifError;
use super::store::Reader;
use crate::record::video::output;

fn written(error: EncodingError) -> GifError {
    match error {
        EncodingError::Io(error) => error.into(),
        error => GifError::Io(io::Error::other(error)),
    }
}

pub(super) fn encode(
    frames: &Path,
    part: &Path,
    name: &str,
    cancel: &AtomicBool,
    mut progress: impl FnMut(f32),
) -> Result<PathBuf, GifError> {
    let mut reader = Reader::open(frames)?;
    let file = File::create_new(part)?;
    // From here on the part file is ours.
    let done = write(&mut reader, file, cancel, &mut progress)
        .and_then(|()| Ok(output::publish(part, name)?));
    if done.is_err() {
        // Nothing to add if it cannot be removed: the first error is what counts.
        let _ = std::fs::remove_file(part);
    }
    done
}

/// Pictures on their way into the file.
struct Canvas<W: Write> {
    encoder: Encoder<W>,
    width: u32,
    /// What the viewer sees after the pictures so far.
    shown: Option<Vec<u8>>,
    /// Encoded and not yet written: its delay is known when the next one comes.
    pending: Option<Frame<'static>>,
}

impl<W: Write> Canvas<W> {
    /// Shows `rgb` for `delay` hundredths of a second.
    fn add(&mut self, rgb: Vec<u8>, delay: u16) -> Result<(), GifError> {
        let Some(made) = frame::make(self.shown.as_deref(), &rgb, self.width) else {
            if let Some(pending) = &mut self.pending {
                pending.delay = pending.delay.saturating_add(delay);
            }
            return Ok(());
        };
        self.flush()?;
        self.pending = Some(Frame {
            delay,
            dispose: DisposalMethod::Keep,
            transparent: made.transparent,
            left: made.left as u16,
            top: made.top as u16,
            width: made.width as u16,
            height: made.height as u16,
            palette: Some(made.palette),
            buffer: Cow::Owned(made.pixels),
            ..Frame::default()
        });
        self.shown = Some(rgb);
        Ok(())
    }

    fn flush(&mut self) -> Result<(), GifError> {
        match self.pending.take() {
            Some(frame) => self.encoder.write_frame(&frame).map_err(written),
            None => Ok(()),
        }
    }
}

fn write(
    reader: &mut Reader,
    file: File,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<(), GifError> {
    let (width, height) = reader.size;
    let mut encoder =
        Encoder::new(BufWriter::new(file), width as u16, height as u16, &[]).map_err(written)?;
    encoder.set_repeat(Repeat::Infinite).map_err(written)?;
    let mut canvas = Canvas {
        encoder,
        width,
        shown: None,
        pending: None,
    };
    let mut held = reader.next()?.ok_or(GifError::Empty)?;
    // Times are measured from the first picture; `from` is where the held one begins.
    let origin = held.start;
    let mut from = Duration::ZERO;
    while let Some(next) = reader.next()? {
        if cancel.load(SeqCst) {
            return Err(GifError::Cancelled);
        }
        let until = next.start.saturating_sub(origin);
        let length = delay(from, until);
        // One too short to be shown is left out; its time goes to the next.
        if length >= MIN_DELAY {
            canvas.add(held.rgb, length)?;
            from = until;
        }
        held = next;
        progress(reader.read as f32 / reader.length.max(1) as f32);
    }
    if cancel.load(SeqCst) {
        return Err(GifError::Cancelled);
    }
    let length = delay(from, held.end.saturating_sub(origin)).max(MIN_DELAY);
    canvas.add(held.rgb, length)?;
    canvas.flush()?;
    let mut out = canvas.encoder.into_inner().map_err(written)?;
    out.flush()?;
    out.get_ref().sync_all()?;
    progress(1.0);
    Ok(())
}
