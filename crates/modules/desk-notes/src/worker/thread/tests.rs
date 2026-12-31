use std::sync::Arc;

use tt_core::AppPaths;
use tt_core::paths::Environment;
use tt_win::clipboard::{ClipboardError, Content};

use super::*;

/// Lives as long as the thread's jobs do.
struct Held(#[allow(dead_code)] Arc<()>);

impl System for Held {
    fn read(&mut self) -> Result<Content, ClipboardError> {
        Err(ClipboardError::Busy)
    }

    fn write_text(&mut self, _: String) -> Result<(), ClipboardError> {
        Ok(())
    }

    fn open_link(&mut self, _: &str) -> bool {
        true
    }
}

#[test]
fn dropping_the_worker_ends_its_thread() {
    let root = tempfile::tempdir().expect("temporary folder");
    let environment = Environment {
        data_dir: Some(root.path().into()),
        ..Environment::default()
    };
    let paths = AppPaths::resolve(&environment).expect("paths");
    let alive = Arc::new(());
    let files = Files::new(paths, Held(alive.clone()));
    let worker = Thread::start(files, || {}).expect("thread");

    drop(worker);

    assert_eq!(Arc::strong_count(&alive), 1);
}
