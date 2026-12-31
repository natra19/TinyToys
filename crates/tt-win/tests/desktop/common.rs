use std::io::Write;
use std::thread;
use std::time::{Duration, Instant};

use tt_win::clipboard::{self, Item, READ_TIMEOUT};
use tt_win::test_support::{ClipboardGuard, DesktopSession, skip, write_clipboard};

pub const V: u16 = 0x56;
pub const C: u16 = 0x43;
pub const A: u16 = 0x41;

/// The lock and the saved clipboard. Field order: restore before unlocking.
pub struct Desktop {
    pub _clipboard: ClipboardGuard,
    pub session: DesktopSession,
}

/// `None` means skip; the reason has been printed.
pub fn desktop() -> Option<Desktop> {
    let session = DesktopSession::acquire()
        .map_err(|e| skip(&e.to_string()))
        .ok()?;
    let clipboard = ClipboardGuard::save().map_err(|e| skip(&e)).ok()?;
    Some(Desktop {
        _clipboard: clipboard,
        session,
    })
}

/// A measured result, printed past the capture. Never clipboard content.
pub fn report(line: &str) {
    let _ = writeln!(std::io::stderr(), "RESULT {line}");
}

pub fn wait_until(timeout: Duration, mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    loop {
        if done() {
            return true;
        }
        if start.elapsed() >= timeout {
            return false;
        }
        thread::sleep(Duration::from_millis(2));
    }
}

/// A test write that stays out of the clipboard history.
pub fn write_hidden(items: Vec<Item>) -> u32 {
    write_clipboard(items).expect("test write")
}

pub fn clipboard_text() -> Option<String> {
    clipboard::read(READ_TIMEOUT).expect("read").text
}
