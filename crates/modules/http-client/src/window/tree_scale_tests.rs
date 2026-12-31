//! A tree of 5,000 requests: only the rows in view are made, and opening, scrolling and typing
//! stay quick. The times are printed; the limits only catch a change of kind.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use i_slint_backend_testing::ElementQuery;
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model};
use tt_http::model::Request;
use tt_http::store::CollectionDir;

use super::desktop::Reply;
use super::render_tests::Screen;
use super::trust_tests::{put, rel};
use crate::request::empty_request;

const REQUESTS: usize = 5_000;

fn collection(folder: &tempfile::TempDir) -> CollectionDir {
    let dir = CollectionDir::create(
        folder.path(),
        "Large",
        [9; 16],
        tt_win::atomic_file::move_new,
    )
    .expect("a collection");
    let first = Request {
        name: "Request 0000".to_owned(),
        url: "https://api.example.com/v1/books/0".to_owned(),
        ..empty_request()
    };
    put(&dir, &rel("request-0000.toml"), &first);
    let text = std::fs::read_to_string(dir.root().join("request-0000.toml")).expect("written");
    for n in 1..REQUESTS {
        let text = text.replace("Request 0000", &format!("Request {n:04}"));
        std::fs::write(dir.root().join(format!("request-{n:04}.toml")), text).expect("written");
    }
    dir
}

fn rows_made(screen: &Screen) -> usize {
    ElementQuery::from_root(&screen.setup.ui())
        .match_descendants()
        .match_predicate(|e| {
            e.accessible_label()
                .is_some_and(|label| label.starts_with("GET Request "))
        })
        .find_all()
        .iter()
        // one element answers once for each component it is built from
        .filter_map(|e| e.accessible_label())
        .collect::<std::collections::BTreeSet<_>>()
        .len()
}

fn timed(what: &str, work: impl FnOnce()) -> Duration {
    let started = Instant::now();
    work();
    let took = started.elapsed();
    eprintln!("{REQUESTS} requests, {what}: {} ms", took.as_millis());
    took
}

fn pointer(screen: &Screen, event: WindowEvent) {
    screen.setup.ui().window().dispatch_event(event);
    screen.settle();
}

fn run() {
    let screen = Screen::new(false);
    screen.screen.set_size(slint::PhysicalSize::new(1100, 720));
    let folder = tempfile::tempdir().expect("folder");
    let dir = collection(&folder);
    let keys = |screen: &Screen| {
        for n in 1..=10 {
            screen.edit("url", &"https://a.test/"[..n]);
        }
    };
    timed("10 keys in the URL, no collection open", || keys(&screen));
    screen.edit("url", "");
    let opened = timed("open", || {
        screen.act("open-collection", 0);
        let token = *screen
            .setup
            .desktop
            .picks
            .borrow()
            .last()
            .expect("a dialog");
        screen.setup.reply(Reply::Picked {
            token,
            path: Some(PathBuf::from(dir.root())),
        });
        screen.settle();
        if screen.setup.data(|d| d.get_tree().row_count()) == 1 {
            screen.act("tree-click", 0);
        }
    });
    assert_eq!(
        screen.setup.data(|d| d.get_tree().row_count()),
        REQUESTS + 1
    );
    let made = rows_made(&screen);
    assert!(made > 5 && made < 40, "{made} rows made");

    let at = LogicalPosition::new(100.0, 250.0);
    let scrolled = timed("20 wheel steps", || {
        for _ in 0..20 {
            pointer(
                &screen,
                WindowEvent::PointerScrolled {
                    position: at,
                    delta_x: 0.0,
                    delta_y: -600.0,
                },
            );
        }
    });
    assert!(rows_made(&screen) < 40);
    let first = screen
        .setup
        .data(|d| d.get_tree().row_data(1).expect("a row"));
    assert_eq!(first.name, "Request 0000");
    screen.draw("tree-large-scrolled");

    let typed = timed("10 keys in the URL", || keys(&screen));
    timed("10 syncs of the window", || {
        screen.setup.window(|w| {
            for _ in 0..10 {
                w.inner().sync();
            }
        });
    });

    // a drag goes on while the list scrolls under it
    pointer(&screen, WindowEvent::PointerMoved { position: at });
    pointer(
        &screen,
        WindowEvent::PointerPressed {
            position: at,
            button: PointerEventButton::Left,
        },
    );
    let edge = LogicalPosition::new(100.0, 140.0);
    pointer(&screen, WindowEvent::PointerMoved { position: edge });
    assert!(!screen.setup.data(|d| d.get_drag_label()).is_empty());
    for _ in 0..30 {
        slint::platform::update_timers_and_animations();
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(40));
        screen.settle();
    }
    assert!(!screen.setup.data(|d| d.get_drag_label()).is_empty());
    // only the default size: at the least one the sidebar is a drawer
    screen.at("tree-large-drag", 1100, 720);
    pointer(
        &screen,
        WindowEvent::PointerReleased {
            position: edge,
            button: PointerEventButton::Left,
        },
    );
    assert!(screen.setup.data(|d| d.get_drag_label()).is_empty());

    for took in [opened, scrolled, typed] {
        assert!(took < Duration::from_secs(20), "{took:?}");
    }
}

#[test]
fn a_tree_of_5000_requests_opens_scrolls_and_types_quickly() {
    std::thread::spawn(run).join().expect("runs");
}
