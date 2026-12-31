//! The longest values the limits allow, in the one-line fields that show them, through the
//! software renderer: a field that takes minutes would freeze the window.

use std::time::{Duration, Instant};

use super::render_tests::Screen;
use crate::jobs::fake::Answer;

/// Far above what an ordinary field takes in a debug build, far below what would be a hang.
const PATIENCE: Duration = Duration::from_secs(20);

#[test]
fn the_longest_allowed_values_are_shown_in_bounded_time() {
    let screen = Screen::new(false);
    let timed = |what: &str, work: &dyn Fn()| {
        let started = Instant::now();
        work();
        let took = started.elapsed();
        eprintln!("{what}: {took:?}");
        assert!(took < PATIENCE, "{what} took {took:?}");
    };
    let url = format!("http://a.test/x?q={}", "a".repeat(64_000));
    timed("a 64 KB URL", &|| {
        screen.edit("url", &url);
        screen.draw("long-url");
    });
    screen.edit("url", "http://a.test/x");
    let value = "v".repeat(1_000_000);
    timed("a 1 MB header value", &|| {
        screen.edit("headers:0:name", "X-Big");
        screen.edit("headers:0:value", &value);
        screen.act("section", 2);
        screen.draw("long-header");
    });
    screen.send(Answer::ok(200, &[], "ok"));
}
