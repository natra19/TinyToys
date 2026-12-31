//! Every text of a recording, and the numbers in them. Pure.

use std::path::Path;
use std::time::Duration;

use tt_core::capture::record::stop::StopReason;

use super::Choices;

pub(crate) const NEEDS_MEDIA_PACK: &str =
    "Recording needs the Media Feature Pack. Install it from Windows Settings.";
pub(crate) const NEEDS_NEWER_WINDOWS: &str = "Recording needs a newer version of Windows.";
pub(crate) const ONE_SCREEN: &str = "Record one screen at a time.";
pub(crate) const TOO_SMALL: &str = "Select an area of at least 64 \u{d7} 64 pixels.";
pub(crate) const NO_SPACE: &str = "Not enough disk space to record.";
pub(crate) const BAD_FOLDER: &str = "Couldn\u{2019}t save to the recordings folder.";
pub(crate) const NOT_STARTED: &str = "Couldn\u{2019}t start recording.";
pub(crate) const NO_BAR: &str = "Couldn\u{2019}t show the recording bar, so recording was stopped.";
pub(crate) const ALREADY_RECORDING: &str = "A recording is already running.";
pub(crate) const WASHED_OUT: &str = "Colours may look washed out on this HDR display.";
pub(crate) const MICROPHONE_LOST: &str = "Microphone lost";
pub(crate) const SYSTEM_LOST: &str = "System sound lost";
pub(crate) const DROPPED: &str = "Some pictures were dropped.";
pub(crate) const SAVING_SLOWLY: &str = "Saving is taking long.";
pub(crate) const HIDDEN_BAR: &str = "This Windows version can\u{2019}t keep the recording bar \
                                     out of the video, so it is hidden. Stop from the tray or \
                                     with the record shortcut.";
/// When it cannot be said that a file was saved.
pub(crate) const RECORDING_STOPPED: &str = "Recording stopped.";
/// The display changed during the countdown.
pub(crate) const DISPLAY_CHANGED: &str = "Display changed. Record again.";
pub(crate) const STOPPED_AND_SAVED: &str = "Recording stopped and saved.";
pub(crate) const INTERRUPTED_KEPT: &str = "An interrupted recording was kept.";
pub(crate) const INTERRUPTED_UNCLEAR: &str = "An interrupted recording couldn\u{2019}t be made \
                                              playable. It is still in your recordings folder.";
pub(crate) const NOT_MOVED: &str = "The recording couldn\u{2019}t be saved under its name. It \
                                    will be recovered the next time TinyToys starts.";
pub(crate) const NOTHING_RECORDED: &str = "Nothing was recorded.";

pub(crate) const GIF_HINT: &str = "GIF has no sound and stops at 30 seconds.";
pub(crate) const GIF_LIMIT: &str = "Stopped at the 30-second limit.";
pub(crate) const GIF_BUSY: &str = "A GIF is still being made. Finish or discard it first.";
/// A save that the app's going stopped.
pub(crate) const COPY_NOT_SAVED: &str = "The trimmed copy was not saved.";
pub(crate) const COPY_SAVED: &str = "The trimmed copy was saved.";
pub(crate) const COPY_UNFINISHED: &str =
    "The trimmed copy was not finished in time. Check the folder.";
pub(crate) const GIF_UNFINISHED: &str = "The GIF was not finished in time. Check the folder.";
pub(crate) const GIF_NOT_SAVED: &str = "The GIF was not saved.";
pub(crate) const GIF_EMPTY: &str = "Nothing was recorded.";
pub(crate) const GIF_DISK_FULL: &str = "The disk is full.";
pub(crate) const GIF_NOT_WRITTEN: &str = "The folder can\u{2019}t be written.";
/// After the reason, while the pictures are still there.
pub(crate) const GIF_KEPT: &str = "The recording is kept until you discard it or quit TinyToys.";

/// `00:42`, and `1:02:03` from an hour on.
pub(crate) fn clock(time: Duration) -> String {
    let s = time.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

/// `0:42`, as on the card.
pub(crate) fn length(time: Duration) -> String {
    let s = time.as_secs();
    if s >= 3600 {
        clock(time)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// `8.4 MB`.
pub(crate) fn size(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let mb = bytes as f64 / MB;
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else if mb >= 0.95 {
        format!("{mb:.1} MB")
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

/// The last three parts of a path: `Videos\TinyToys\Recording ....mp4`.
pub(crate) fn short_path(path: &Path) -> String {
    let parts: Vec<_> = path.iter().collect();
    let from = parts.len().saturating_sub(3);
    let short: std::path::PathBuf = parts[from..].iter().collect();
    short.display().to_string()
}

/// The folder a file is in, as `Videos\TinyToys`.
pub(crate) fn short_folder(path: &Path) -> String {
    let parts: Vec<_> = path.parent().map_or_else(Vec::new, |p| p.iter().collect());
    let from = parts.len().saturating_sub(2);
    let short: std::path::PathBuf = parts[from..].iter().collect();
    short.display().to_string()
}

/// The line under the setup bar. `video` is whether Windows can record an MP4.
pub(crate) fn setup_hint(choices: Choices, video: bool) -> String {
    if choices.gif() {
        return GIF_HINT.to_owned();
    }
    if !video {
        return NEEDS_MEDIA_PACK.to_owned();
    }
    let on = |on| if on { "on" } else { "off" };
    let clicks = if choices.clicks { "shown" } else { "hidden" };
    format!(
        "System sound {} \u{b7} Microphone {} \u{b7} Cursor and clicks {clicks}",
        on(choices.system),
        on(choices.microphone),
    )
}

/// What is said when a recording ended without being asked to. `None` for a stop or discard
/// the user asked for.
pub(crate) fn stopped(reason: StopReason) -> Option<&'static str> {
    Some(match reason {
        StopReason::User | StopReason::Discard => return None,
        StopReason::Quit => STOPPED_AND_SAVED,
        StopReason::Locked => "Recording stopped: the PC was locked.",
        StopReason::Slept => "Recording stopped: the PC went to sleep.",
        StopReason::DisplayChanged => "Recording stopped: the display changed.",
        StopReason::DiskFull => "Recording stopped: the disk is full.",
        StopReason::FileTooLarge => "Recording stopped: the file reached the drive\u{2019}s limit.",
        StopReason::TimeLimit => "Recording stopped: the time limit was reached.",
        StopReason::SizeLimit => "Recording stopped: the size limit was reached.",
        StopReason::Failed => "Recording stopped unexpectedly. The part recorded so far was kept.",
    })
}

/// The notice for a saved recording: the reason, and for a full disk what was kept.
pub(crate) fn saved_notice(reason: StopReason, length_of: Duration, path: &Path) -> Option<String> {
    let text = stopped(reason)?;
    Some(match reason {
        StopReason::DiskFull | StopReason::FileTooLarge => format!(
            "{text} Kept the first {} in {}.",
            length(length_of),
            short_folder(path)
        ),
        _ => text.to_owned(),
    })
}
