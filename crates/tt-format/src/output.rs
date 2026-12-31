//! A text writer that stops at the output limit.

use super::{Error, MAX_OUTPUT};

pub(crate) struct Output {
    text: String,
    limit: usize,
}

impl Output {
    pub(crate) fn new() -> Self {
        Output {
            text: String::new(),
            limit: MAX_OUTPUT,
        }
    }

    pub(crate) fn push(&mut self, part: &str) -> Result<(), Error> {
        if self.text.len() + part.len() > self.limit {
            return Err(Error::OutputTooLarge);
        }
        self.text.push_str(part);
        Ok(())
    }

    /// A line break and `depth` indent units.
    pub(crate) fn line(
        &mut self,
        line_break: &str,
        indent: &str,
        depth: usize,
    ) -> Result<(), Error> {
        self.push(line_break)?;
        (0..depth).try_for_each(|_| self.push(indent))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub(crate) fn ends_with_break(&self) -> bool {
        self.text.ends_with(['\n', '\r'])
    }

    pub(crate) fn finish(self) -> String {
        self.text
    }
}
