//! PresentMon's CSV output, read line by line with a bound.

use std::io::BufRead;
use std::time::Duration;

use super::Frame;

/// Longer lines are dropped; a real row is a few hundred bytes.
const MAX_LINE: usize = 4096;

/// Lines that ended with a newline and fit the bound. A half line at the end of
/// the stream or an over-long one is never returned.
pub(super) struct Lines<R> {
    source: R,
    line: Vec<u8>,
}

impl<R: BufRead> Lines<R> {
    pub(super) fn new(source: R) -> Self {
        Self {
            source,
            line: Vec::new(),
        }
    }

    /// `None` at the end of the stream or on a read error.
    pub(super) fn next_line(&mut self) -> Option<String> {
        self.line.clear();
        let mut too_long = false;
        loop {
            let chunk = self.source.fill_buf().ok()?;
            if chunk.is_empty() {
                return None;
            }
            let newline = chunk.iter().position(|&byte| byte == b'\n');
            let part = &chunk[..newline.unwrap_or(chunk.len())];
            too_long |= self.line.len() + part.len() > MAX_LINE;
            if !too_long {
                self.line.extend_from_slice(part);
            }
            let used = part.len() + usize::from(newline.is_some());
            self.source.consume(used);
            if newline.is_none() {
                continue;
            }
            if too_long {
                self.line.clear();
                too_long = false;
                continue;
            }
            // only the application name can be other than ASCII
            return Some(String::from_utf8_lossy(&self.line).trim_end().to_string());
        }
    }
}

/// Where the wanted values are, counted from the end of a row: the first
/// column is the program's file name, which may itself contain commas.
#[derive(Debug)]
pub(super) struct Columns {
    count: usize,
    time: usize,
    interval: usize,
    swap_chain: Option<usize>,
}

impl Columns {
    /// `None` if the line is not the header.
    pub(super) fn from_header(line: &str) -> Option<Self> {
        let names: Vec<&str> = line.trim_start_matches('\u{feff}').split(',').collect();
        let from_end = |wanted: &str| {
            let at = names
                .iter()
                .position(|name| name.trim().eq_ignore_ascii_case(wanted))?;
            Some(names.len() - at)
        };
        Some(Self {
            count: names.len(),
            time: from_end("TimeInSeconds")?,
            interval: from_end("MsBetweenPresents")?,
            swap_chain: from_end("SwapChainAddress"),
        })
    }

    /// `None` for a short or unreadable row, or one without an interval.
    pub(super) fn frame(&self, line: &str) -> Option<Frame> {
        let fields: Vec<&str> = line.split(',').collect();
        if fields.len() < self.count {
            return None;
        }
        let number = |from_end: usize| -> Option<f64> {
            let value: f64 = fields[fields.len() - from_end].trim().parse().ok()?;
            value.is_finite().then_some(value)
        };
        Some(Frame {
            at: Duration::try_from_secs_f64(number(self.time)?).ok()?,
            interval_ms: number(self.interval).filter(|&ms| ms > 0.0)?,
            swap_chain: self.swap_chain.map_or(0, |from_end| {
                // written as `0x` and hexadecimal digits
                let text = fields[fields.len() - from_end].trim();
                u64::from_str_radix(text.trim_start_matches("0x"), 16).unwrap_or(0)
            }),
        })
    }
}

#[cfg(test)]
mod tests;
