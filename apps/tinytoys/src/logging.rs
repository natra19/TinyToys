//! A daily log file and a panic hook. Neither ever writes content the user produced.

use std::path::Path;

use tracing_appender::rolling::{RollingFileAppender, Rotation};

/// Days of logs kept.
const KEPT_FILES: usize = 7;

pub(crate) fn init(folder: &Path) -> anyhow::Result<()> {
    // the appender looks for old files before it makes the folder, and complains
    std::fs::create_dir_all(folder)?;
    let file = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("tinytoys")
        .filename_suffix("log")
        .max_log_files(KEPT_FILES)
        .build(folder)?;
    tracing_subscriber::fmt()
        .with_writer(file)
        .with_ansi(false)
        .try_init()
        .map_err(|error| anyhow::anyhow!(error))?;
    // the message of a panic may quote data, so only the place is written
    std::panic::set_hook(Box::new(|info| match info.location() {
        Some(at) => tracing::error!(file = at.file(), line = at.line(), "panic"),
        None => tracing::error!("panic"),
    }));
    Ok(())
}
