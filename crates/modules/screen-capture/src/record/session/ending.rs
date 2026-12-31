//! How a run is over: what a recording came to, and what quitting does with it.

use tt_core::capture::record::stop::StopReason;
use tt_win::record::video::{Kept, Outcome};

use super::{Ending, Quit, Run, Saved, Stage};
use crate::record::gif::{Gif, Slot};
use crate::record::tape::{FINISH, Finished, Format};
use crate::record::text;

impl Run {
    /// What is said on the card about a recording that is over.
    fn warnings(&self, dropped: u64) -> Vec<&'static str> {
        [
            (dropped > 0, text::DROPPED),
            (self.bar.washed_out, text::WASHED_OUT),
            (self.bar.system_lost, text::SYSTEM_LOST),
            (self.bar.microphone_lost, text::MICROPHONE_LOST),
        ]
        .into_iter()
        .filter_map(|(on, warning)| on.then_some(warning))
        .collect()
    }

    pub(super) fn concluded_gif(&mut self, mut gif: Gif) -> Ending {
        self.view.running(false);
        if gif.reason == StopReason::Discard {
            return if self.bar_failed {
                Ending::notice(text::NO_BAR)
            } else {
                Ending::default()
            };
        }
        if !gif.pictures.full() {
            return Ending::notice(if self.bar_failed {
                text::NO_BAR
            } else {
                match gif.reason {
                    StopReason::Failed => text::NOT_STARTED,
                    _ => text::NOTHING_RECORDED,
                }
            });
        }
        gif.warnings = self.warnings(gif.dropped);
        let notice = if self.bar_failed {
            Some(text::NO_BAR.to_owned())
        } else {
            match gif.reason {
                // said on the card
                StopReason::TimeLimit => {
                    gif.warnings.push(text::GIF_LIMIT);
                    None
                }
                reason => text::stopped(reason).map(str::to_owned),
            }
        };
        Ending {
            notice,
            gif: Some(gif),
            ..Ending::default()
        }
    }

    pub(super) fn concluded(&mut self, outcome: Outcome) -> Ending {
        self.view.running(false);
        let warnings = self.warnings(outcome.dropped);
        match outcome.kept {
            Kept::Saved { path, bytes } => Ending {
                notice: if self.bar_failed {
                    Some(text::NO_BAR.to_owned())
                } else {
                    text::saved_notice(outcome.reason, outcome.duration, &path)
                },
                saved: Some(Saved {
                    path,
                    bytes,
                    duration: outcome.duration,
                    warnings,
                }),
                microphone: false,
                gif: None,
            },
            Kept::Part(_) => Ending::notice(if self.bar_failed {
                text::NO_BAR
            } else {
                text::NOT_MOVED
            }),
            Kept::Nothing => {
                if self.bar_failed {
                    Ending::notice(text::NO_BAR)
                } else {
                    match outcome.reason {
                        StopReason::Discard => Ending::default(),
                        StopReason::Failed => Ending::notice(text::NOT_STARTED),
                        _ => Ending::notice(text::NOTHING_RECORDED),
                    }
                }
            }
        }
    }

    /// Module off, quit and a panic: what was recorded is finished before returning. What
    /// to say about it, or the pictures of a GIF that are still to be encoded; nothing when it
    /// was to be thrown away or nothing was being recorded.
    pub(crate) fn quit(&mut self) -> Quit {
        let (finished, gif) = match std::mem::replace(&mut self.stage, Stage::Over) {
            Stage::Recording(take) => {
                let gif = take.gif();
                (take.finish(StopReason::Quit), gif)
            }
            Stage::Starting { coming, stop } => {
                let (finished, gif) = match coming.recv_timeout(FINISH) {
                    Ok(Ok(take)) => {
                        let gif = take.gif();
                        (take.finish(stop.unwrap_or(StopReason::Quit)), gif)
                    }
                    _ => (Finished::Unknown, None),
                };
                if stop == Some(StopReason::Discard) {
                    return Quit::default();
                }
                (finished, gif)
            }
            Stage::Ending { done, reason, gif } => {
                // Ends with an error when the finishing thread drops its sender.
                let finished = done.recv_timeout(FINISH).unwrap_or(Finished::Unknown);
                if reason == StopReason::Discard {
                    return Quit::default();
                }
                (finished, gif)
            }
            Stage::Counting(_) | Stage::Over => return Quit::default(),
        };
        if let Some(pictures) = gif.filter(Slot::full) {
            let gif = Gif {
                reason: StopReason::Quit,
                duration: std::time::Duration::ZERO,
                dropped: 0,
                warnings: Vec::new(),
                pictures,
            };
            return Quit {
                gif: Some(gif),
                notice: None,
            };
        }
        let gif = matches!(self.order.format, Format::Gif { .. });
        Quit {
            notice: Some(without_gif(gif, &finished)),
            gif: None,
        }
    }
}

/// What to say when there are no pictures of a GIF to encode. For a GIF that means it is
/// lost, whatever the reason: it did not end in time, or nothing was recorded.
pub(super) fn without_gif(gif: bool, finished: &Finished) -> &'static str {
    match finished {
        _ if gif => text::GIF_NOT_SAVED,
        Finished::Saved => text::STOPPED_AND_SAVED,
        Finished::NotSaved | Finished::Unknown => text::RECORDING_STOPPED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gif_without_pictures_is_said_to_be_lost() {
        for finished in [Finished::Unknown, Finished::NotSaved, Finished::Saved] {
            assert_eq!(without_gif(true, &finished), text::GIF_NOT_SAVED);
        }
        assert_eq!(
            without_gif(false, &Finished::Unknown),
            text::RECORDING_STOPPED
        );
        assert_eq!(
            without_gif(false, &Finished::Saved),
            text::STOPPED_AND_SAVED
        );
    }
}
