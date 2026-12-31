//! The engine with stand-in windows, a stand-in clipboard and the real files of a temporary
//! folder. Jobs run only when the test settles, so that orderings can be arranged.

mod desktop;
mod fake;
mod loss;
mod open;
mod review;
mod saving;

use std::time::Duration;

use super::*;
use fake::Disk;
