//! Work off the UI thread: two lanes (views, disk) and one named thread per running request.
//! Nothing here polls, and nothing runs while the window is closed.

pub(crate) mod build;
pub(crate) mod exchange;
#[cfg(test)]
pub(crate) mod fake;
pub(crate) mod lane;
pub(crate) mod stream;
pub(crate) mod timeline;
pub(crate) mod token;
pub(crate) mod transport;

#[cfg(test)]
mod name_tests;
#[cfg(test)]
mod tests;

/// Requests running at once.
pub(crate) const MAX_RUNNING: usize = 8;
pub(crate) const TOO_MANY_RUNNING: &str = "Eight requests are already running.";
