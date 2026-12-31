//! CP-01 and CP-04: the picks that copy, three copies each.
//!
//! What the app copies is a normal clipboard entry, so these add to the user's history. They
//! need `TINYTOYS_E2E_HISTORY=1`. Before every copy the history must have room; right after it
//! the new entry is deleted by its id, once its text is seen to be the expected test code. A
//! copy that fails or cannot be cleaned up stops every later one of the run.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::Duration;

use e2e::{App, Desk, wait_for, wait_until};
use tt_win::clipboard_history::{count, delete, ids, read_item};
use tt_win::input::Modifiers;
use tt_win::test_support::{ClipboardGuard, chord, click};

use crate::advanced_copy::clipboard_text;
use crate::color_picker_support::*;
use crate::common::{SETTINGS, VK_ENTER, VK_ESCAPE};
use crate::history::{history_allowed, history_enabled};

const TIMEOUT: Duration = Duration::from_secs(5);
/// Windows keeps 25 entries; above this the scenarios stop.
const MOST_HELD: usize = 22;
const MOST_COPIES: usize = 3;
/// Set while a copy is under way, so that it stays set when one fails.
static UNCLEAN: AtomicBool = AtomicBool::new(false);

fn text_of(id: &str) -> Option<String> {
    read_item(id, TIMEOUT).ok().and_then(|content| content.text)
}

/// The app's copies, one at a time. Dropping it removes an entry a failure left behind.
pub struct Copies<'a> {
    desk: &'a Desk,
    /// History entries made and deleted.
    made: Cell<usize>,
    pending: RefCell<Option<(HashSet<String>, String)>>,
}

impl<'a> Copies<'a> {
    /// `None` after a skip.
    pub fn new(desk: &'a Desk) -> Option<(ClipboardGuard, Self)> {
        if !history_allowed(desk) {
            return None;
        }
        let guard = keep_clipboard(desk)?;
        let copies = Self {
            desk,
            made: Cell::new(0),
            pending: RefCell::default(),
        };
        copies.room().then_some((guard, copies))
    }

    fn held(&self) -> usize {
        count(TIMEOUT).expect("history count")
    }

    fn room(&self) -> bool {
        if UNCLEAN.load(SeqCst) {
            self.desk
                .skip("an earlier copy of this run failed: no further copy");
            return false;
        }
        if !history_enabled() {
            self.desk.skip("the clipboard history is off");
            return false;
        }
        let held = self.held();
        if held > MOST_HELD {
            self.desk.skip(&format!(
                "the clipboard history holds {held} items, more than {MOST_HELD}"
            ));
        }
        held <= MOST_HELD
    }

    /// Runs `act`, which makes the app copy `code`, checks the clipboard and removes the new
    /// history entry. False after a skip: the scenario must stop.
    #[track_caller]
    #[must_use]
    pub fn copy(&self, code: &str, act: impl FnOnce()) -> bool {
        if !self.room() {
            return false;
        }
        assert!(
            self.made.get() < MOST_COPIES,
            "more than {MOST_COPIES} copies"
        );
        let held = self.held();
        UNCLEAN.store(true, SeqCst);
        let before: HashSet<String> = ids(TIMEOUT).expect("history ids").into_iter().collect();
        *self.pending.borrow_mut() = Some((before.clone(), code.to_owned()));
        act();
        wait_until(&format!("the clipboard to hold exactly {code}"), || {
            clipboard_text().as_deref() == Some(code)
        });
        let new = wait_for("the history entry of the copy", || {
            let mut now = ids(TIMEOUT).ok()?;
            now.retain(|id| !before.contains(id));
            (!now.is_empty()).then_some(now)
        });
        let (own, foreign): (Vec<_>, Vec<_>) = new
            .into_iter()
            .partition(|id| text_of(id).as_deref() == Some(code));
        assert_eq!(own.len(), 1, "new history entries with the text {code}");
        delete(&own[0], TIMEOUT).expect("history delete");
        wait_until("the history count to be back", || {
            self.held() == held + foreign.len()
        });
        self.pending.borrow_mut().take();
        self.made.set(self.made.get() + 1);
        UNCLEAN.store(false, SeqCst);
        println!("{}: history entry made and deleted", self.desk.id);
        true
    }
}

impl Drop for Copies<'_> {
    fn drop(&mut self) {
        if let Some((before, code)) = self.pending.borrow_mut().take() {
            for id in ids(TIMEOUT).unwrap_or_default() {
                if !before.contains(&id) && text_of(&id).as_deref() == Some(code.as_str()) {
                    let _ = delete(&id, TIMEOUT);
                }
            }
        }
    }
}

/// A real left click where the pointer is aimed; then the notice and the free screen.
#[track_caller]
fn click_pick(desk: &Desk, app: &App, scene: &Scene, at: (i32, i32), code: &str) {
    aim(desk, app, scene, at, code);
    let overlay = in_front(app);
    click(&desk.session, &overlay, scene.at(at.0, at.1)).expect("click");
    wait_said(app, &format!("Copied {code}"));
    wait_gone(app);
}

#[track_caller]
fn untouched(scene: &Scene) {
    let (_, buttons, menus) = scene.canvas.received();
    assert_eq!((buttons, menus), (0, 0), "the click reached the window");
    assert_no_modifier();
}

#[test]
#[ignore = "uses the real desktop"]
fn cp01_pick_copies_the_code() {
    let Some(desk) = Desk::acquire("CP-01") else {
        return;
    };
    let Some((_clipboard, copies)) = Copies::new(&desk) else {
        return;
    };
    println!("CP-01: history holds {} before", copies.held());
    let app = App::launch("CP-01", SETTINGS);
    let scene = Scene::open();
    if by_hotkey(&desk, &copies, &app, &scene) && by_enter_in_rgb(&desk, &copies, &app, &scene) {
        by_button_with_details(&desk, &copies, &app, &scene);
    }
    assert_no_codes(&app);
    println!("CP-01: history holds {} after", copies.held());
}

fn by_hotkey(desk: &Desk, copies: &Copies, app: &App, scene: &Scene) -> bool {
    let clicked = copies.copy(A, || {
        scene.pick(desk, app);
        click_pick(desk, app, scene, (50, 100), A);
        scene.wait_front();
    });
    untouched(scene);
    clicked
}

fn by_enter_in_rgb(desk: &Desk, copies: &Copies, app: &App, scene: &Scene) -> bool {
    choose(desk, app, &[("format-rgb", "format", "rgb")]);
    let code = "rgb(193, 87, 46)";
    let entered = copies.copy(code, || {
        scene.pick(desk, app);
        aim(desk, app, scene, (205, 100), code);
        key(desk, app, Modifiers::NONE, VK_ENTER);
        wait_said(app, &format!("Copied {code}"));
        wait_gone(app);
        scene.wait_front();
    });
    untouched(scene);
    entered
}

/// Started with the page's button. The Copy buttons of the details window are not pressed.
fn by_button_with_details(desk: &Desk, copies: &Copies, app: &App, scene: &Scene) {
    choose(
        desk,
        app,
        &[
            ("format-hex", "format", "hex"),
            ("after-pick-details", "after_pick", "details"),
        ],
    );
    let window = page(desk, app);
    let shown = copies.copy(C, || {
        window.click(desk, "pick-color");
        wait_picking(app);
        click_pick(desk, app, scene, (300, 100), C);
    });
    if !shown {
        return;
    }
    let details = wait_for("the Color details window", || details_window(app));
    for line in [
        "HEX #5D2F8B",
        "RGB rgb(93, 47, 139)",
        "HSL hsl(270, 49%, 36%)",
        "OKLCH oklch(41.3% 0.148 303.5)",
    ] {
        wait_until(&format!("the window to show {line}"), || {
            details.shows(line)
        });
    }
    wait_until("the details window in front", || {
        details.target().is_foreground()
    });
    chord(&desk.session, &details.target(), Modifiers::NONE, VK_ESCAPE).expect("Esc");
    wait_until("the details window closed", || {
        details_window(app).is_none()
    });
    wait_until("the focus back in the settings window", || {
        window.target().is_foreground()
    });
    untouched(scene);
}

#[test]
#[ignore = "uses the real desktop"]
fn cp04_recent_colors_are_kept() {
    let Some(desk) = Desk::acquire("CP-04") else {
        return;
    };
    let Some((_clipboard, copies)) = Copies::new(&desk) else {
        return;
    };
    println!("CP-04: history holds {} before", copies.held());
    kept(&desk, &copies);
    println!("CP-04: history holds {} after", copies.held());
}

/// Two colours come from the file; a new one and a seeded one are picked, one is copied from
/// the list.
fn kept(desk: &Desk, copies: &Copies) {
    let seeded = format!("colors = [\"{C}\", \"{B}\"]\n");
    let mut app = App::launch_prepared("CP-04", SETTINGS, |data| {
        fs::write(data.join("colors.toml"), seeded).expect("colors.toml");
    });
    let scene = Scene::open();
    for (at, code, stored) in [((50, 100), A, [A, C, B]), ((205, 100), B, [B, A, C])] {
        let picked = copies.copy(code, || {
            scene.pick(desk, &app);
            click_pick(desk, &app, &scene, at, code);
            scene.wait_front();
        });
        if !picked {
            return;
        }
        wait_stored(&app, &stored);
    }
    drop(scene);
    assert_no_codes(&app);
    app.restart();
    let window = page(desk, &app);
    wait_recent(&window, &[B, A, C]);
    window.click(desk, "remove-recent-1");
    wait_recent(&window, &[B, C]);
    wait_stored(&app, &[B, C]);
    let copied = copies.copy(C, || {
        window.click(desk, "recent-1");
        wait_said(&app, &format!("Copied {C}"));
    });
    if !copied {
        return;
    }
    wait_recent(&window, &[B, C]);
    scroll_down_to(desk, &window, "clear-recent");
    window.click(desk, "clear-recent");
    wait_recent(&window, &[]);
    wait_stored(&app, &[]);
    wait_until("the empty list text", || {
        window.shows("No colors picked yet.")
    });
    assert_no_codes(&app);
}

/// Only the number of items, to compare before and after a run.
#[test]
#[ignore = "reads the clipboard history count"]
fn cp00_history_count() {
    if history_enabled() {
        println!(
            "CP-00: history holds {}",
            count(TIMEOUT).expect("history count")
        );
    } else {
        println!("CP-00: history is off");
    }
}
