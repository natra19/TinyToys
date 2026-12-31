//! A source opened on first need that stays failed until it is retried.

use tt_core::perf::{Reading, Unavailable};

#[derive(Default)]
pub(super) enum Slot<T> {
    #[default]
    Closed,
    Open(T),
    Failed,
}

impl<T> Slot<T> {
    /// `name` and the error code are all that is logged.
    pub(super) fn get_or_open(
        &mut self,
        name: &'static str,
        open: impl FnOnce() -> Result<T, u32>,
    ) -> Reading<&mut T> {
        if matches!(self, Self::Closed) {
            *self = match open() {
                Ok(source) => Self::Open(source),
                Err(code) => {
                    tracing::warn!(
                        source = name,
                        code = format_args!("{code:#010x}"),
                        "not opened"
                    );
                    Self::Failed
                }
            };
        }
        match self {
            Self::Open(source) => Ok(source),
            Self::Closed | Self::Failed => Err(Unavailable::Failed),
        }
    }

    pub(super) fn retry(&mut self) {
        if matches!(self, Self::Failed) {
            *self = Self::Closed;
        }
    }
}
