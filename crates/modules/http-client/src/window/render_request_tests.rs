//! Pictures of the request's tabs and the timeline (see `render_tests`). Nothing is sent: the
//! timelines are recorded by hand.

use std::thread::sleep;
use std::time::{Duration, SystemTime};

use slint::PhysicalSize;
use slint::platform::WindowEvent;
use tt_win::http::{Certificate, Head, HttpErrorKind, HttpVersion, Phase, Timing, Tls, TlsVersion};

use super::render_tests::Screen;
use crate::jobs::fake::Answer;
use crate::jobs::timeline::Trace;

const BODY: &str = "{\n  \"name\": \"Lantern\",\n  \"tags\": [\"paper\", \"light\"],\n  \"note\": \"a rather long line that goes on and on past the edge of a narrow window, {{base}}\"\n}";

const PASTE: &str = "session=abc123; theme=dark; __Host-id=9f8e7d; broken";

fn head(status: u16, reused: bool) -> Head {
    Head {
        status,
        reason: Vec::new(),
        version: HttpVersion::Http2,
        headers: Vec::new(),
        reused,
        timing: Timing {
            lookup: (!reused).then(|| Duration::from_millis(18)),
            connect: (!reused).then(|| Duration::from_millis(31)),
            tls: (!reused).then(|| Duration::from_millis(42)),
            waiting: Duration::from_millis(60),
            until_headers: Duration::from_millis(160),
        },
        server: (!reused).then(|| "203.0.113.7:443".parse().expect("address")),
        tls: Some(Tls {
            version: Some(TlsVersion::Tls13),
            certificate: Some(Certificate {
                subject: "api.example.com".into(),
                issuer: "Example CA".into(),
                not_before: SystemTime::UNIX_EPOCH,
                not_after: SystemTime::UNIX_EPOCH + Duration::from_secs(1_900_000_000),
                sha256: [0; 32],
            }),
        }),
    }
}

fn wait(millis: u64) {
    sleep(Duration::from_millis(millis));
}

fn connect(trace: &Trace) {
    trace.phase(Phase::Resolving, 6);
    wait(18);
    trace.phase(Phase::Connecting, 6);
    wait(31);
    trace.phase(Phase::Securing, 6);
    wait(42);
}

fn redirected() -> Trace {
    let trace = Trace::default();
    trace.begin("", "GET", "https://api.example.com/v1/books?page=2".into());
    connect(&trace);
    trace.phase(Phase::Sending, 6);
    wait(4);
    trace.phase(Phase::Waiting, 6);
    wait(60);
    trace.head(&head(302, false));
    trace.cookies(2);
    trace.end_exchange();
    trace.note("Redirect to https://api.example.com/v2/books?page=2");
    trace.begin(
        "Redirect",
        "GET",
        "https://api.example.com/v2/books?page=2".into(),
    );
    trace.phase(Phase::Sending, 6);
    wait(3);
    trace.phase(Phase::Waiting, 6);
    wait(95);
    trace.head(&head(200, true));
    wait(45);
    trace.body(1843, 6120);
    trace.finish();
    trace
}

fn failed() -> Trace {
    let trace = Trace::default();
    trace.begin("", "GET", "https://api.example.com/v1/books".into());
    trace.phase(Phase::Resolving, 6);
    wait(18);
    trace.phase(Phase::Connecting, 6);
    wait(31);
    trace.phase(Phase::Securing, 6);
    wait(60);
    trace.fail("The server's certificate has expired.", false);
    trace
}

fn show(screen: &Screen, trace: Trace) {
    screen.setup.window(|w| {
        let inner = w.inner();
        inner.state.borrow_mut().tab().trace = Some(trace);
    });
    screen.act("res-tab", 4);
}

/// The window at 150 %, where borders and hairlines show their faults.
fn enlarged(screen: &Screen, name: &str) {
    let scale = |scale_factor| {
        let changed = WindowEvent::ScaleFactorChanged { scale_factor };
        screen.screen.dispatch_event(changed);
    };
    scale(1.5);
    screen.at(&format!("{name}-150"), 1650, 1080);
    scale(1.0);
    screen.screen.set_size(PhysicalSize::new(1100, 720));
    screen.settle();
}

/// The least size, then both ends of the splitter at the least height that has one.
fn ends(screen: &Screen, name: &str) {
    screen.at(&format!("{name}-least"), 800, 520);
    screen.act("split", 0);
    screen.at(&format!("{name}-split-top"), 1100, 600);
    screen.act("split", 100);
    screen.at(&format!("{name}-split-bottom"), 1100, 600);
    screen.act("split", 50);
    screen.at(name, 1100, 720);
}

fn request_states(dark: bool) {
    let screen = Screen::new(dark);
    screen.edit("url", "https://api.example.com/v1/books");
    screen.act("section", 6);
    screen.draw("cookies-empty");
    screen.act("cookie-paste", 0);
    screen.edit("cookie-paste", PASTE);
    screen.draw("cookies-paste");
    screen.act("cookie-add", 0);
    screen.draw("cookies-filled");
    enlarged(&screen, "cookies");
    ends(&screen, "cookies");

    screen.act("method", 1);
    screen.act("section", 2);
    screen.act("body-kind", 1);
    screen.edit("body", BODY);
    screen.draw("body-json");
    ends(&screen, "body");
    screen.act("body-kind", 6);
    screen.draw("body-file");
    ends(&screen, "body-file");
    screen.act("body-kind", 7);
    ends(&screen, "body-graphql");
    screen.act("body-kind", 5);
    ends(&screen, "body-multipart");

    screen.act("section", 3);
    screen.act("auth-kind", 5);
    ends(&screen, "auth-oauth");
    enlarged(&screen, "auth-oauth");
    screen.act("auth-kind", 3);
    ends(&screen, "auth-basic");
    screen.act("section", 5);
    screen.draw("settings");
    ends(&screen, "settings");
    for (section, name) in [(0, "params"), (1, "headers"), (4, "captures")] {
        screen.act("section", section);
        ends(&screen, name);
    }
}

fn timeline_states(dark: bool) {
    let screen = Screen::new(dark);
    screen.edit("url", "https://api.example.com/v1/books");
    screen.act("pane", 1);
    screen.send(Answer::ok(200, &[], "ok"));
    show(&screen, redirected());
    screen.draw("timeline-redirect");
    enlarged(&screen, "timeline");
    ends(&screen, "timeline");
    screen.act("res-tab", 3);
    screen.draw("sent");
    screen.send(Answer::failing(HttpErrorKind::CannotConnect));
    screen.draw("failed");
    show(&screen, failed());
    screen.draw("timeline-failed");
}

#[test]
fn request_light() {
    request_states(false);
}

#[test]
fn request_dark() {
    request_states(true);
}

#[test]
fn timeline_light() {
    timeline_states(false);
}

#[test]
fn timeline_dark() {
    timeline_states(true);
}
