//! Checks shared by the formats, run before a parser or a formatter is called.

use std::thread;

use super::{Error, MAX_OUTPUT};

/// The parsers and formatters recurse; this holds their worst case at the depth limits in a
/// build without optimisation. Only used pages are committed.
const STACK: usize = 16 * 1024 * 1024;

/// Runs `work` on a thread with a known stack, and turns a panic into an error. A depth check
/// must still come first: a stack overflow cannot be caught.
pub(crate) fn contained<T: Send>(
    work: impl FnOnce() -> Result<T, Error> + Send,
) -> Result<T, Error> {
    thread::scope(|scope| {
        thread::Builder::new()
            .name("compare-format-parse".to_owned())
            .stack_size(STACK)
            .spawn_scoped(scope, work)
            .map_err(|_| Error::Crashed)?
            .join()
            .unwrap_or(Err(Error::Crashed))
    })
}

/// The first line break of `text`; CRLF if it has none. A lone `\r` is not one.
pub(crate) fn line_break(text: &str) -> &'static str {
    match text.find('\n') {
        Some(at) if !text[..at].ends_with('\r') => "\n",
        _ => "\r\n",
    }
}

/// Estimates what a formatter outside our control may produce by indenting every boundary,
/// and refuses before it allocates that.
#[derive(Default)]
pub(crate) struct Estimate(usize);

impl Estimate {
    /// A place where the formatter may break a line, at `depth` levels of `width` bytes.
    pub(crate) fn boundary(&mut self, depth: usize, width: usize) -> Result<(), Error> {
        self.0 = self.0.saturating_add(depth.saturating_mul(width));
        if self.0 > MAX_OUTPUT {
            return Err(Error::OutputTooLarge);
        }
        Ok(())
    }
}
