//! When the thumbnail is registered and dropped.

use slint::ComponentHandle;
use slint::winit_030::winit::keyboard::NamedKey;
use tt_core::switcher::Open;

use super::fake::{Harness, four, snapshot};
use crate::ui::SwitcherData;

fn previews(h: &Harness) -> Vec<String> {
    let mut lines = h.log();
    lines.retain(|line| line.contains("preview"));
    lines
}

#[test]
fn it_waits_for_the_opening_fade() {
    let h = Harness::open(four());
    h.press(Open::Forward);
    assert!(previews(&h).is_empty());
    h.advance(101);
    assert_eq!(previews(&h), ["preview 4"]);
    let ui = h.opening().ui.clone_strong();
    assert!(ui.global::<SwitcherData<'_>>().get_preview_live());
}

#[test]
fn stepping_swaps_it_at_once_and_never_keeps_the_old_one() {
    let h = Harness::open(four());
    h.advance(250);
    h.advance(101);
    assert_eq!(previews(&h), ["preview 2"]);
    // across apps and inside one, the slot does not move
    h.key(NamedKey::ArrowLeft);
    h.key(NamedKey::ArrowDown);
    assert_eq!(
        previews(&h)[1..],
        ["unpreview 2", "preview 1", "unpreview 1", "preview 3"]
    );
}

#[test]
fn after_a_window_without_one_the_next_needs_no_wait() {
    let mut windows = snapshot(&[(1, "Editor", "a"), (2, "Editor", "b")]);
    windows.windows[0].minimized = true;
    let h = Harness::open(windows);
    h.advance(250);
    h.advance(101);
    assert_eq!(previews(&h), ["preview 2"]);
    h.key(NamedKey::ArrowDown);
    h.key(NamedKey::ArrowDown);
    assert_eq!(previews(&h)[1..], ["unpreview 2", "preview 2"]);
}

#[test]
fn closing_releases_it_at_once() {
    let h = Harness::open(four());
    h.advance(250);
    h.advance(101);
    h.switcher.close();
    assert_eq!(previews(&h), ["preview 2", "unpreview 2"]);
}

#[test]
fn without_motion_it_is_registered_at_once() {
    let h = Harness::new(four());
    h.fake.motion.set(false);
    h.press(Open::Pinned);
    h.ready();
    assert_eq!(previews(&h), ["preview 2"]);
}

#[test]
fn minimized_off_screen_and_refused_windows_keep_the_icon() {
    let mut windows = snapshot(&[(1, "Editor", "a"), (2, "Editor", "b"), (3, "Editor", "c")]);
    windows.windows[1].minimized = true;
    windows.windows[2].on_screen = false;
    let h = Harness::new(windows);
    h.fake.motion.set(false);
    h.press(Open::Pinned);
    h.ready();
    let ui = h.opening().ui.clone_strong();
    let data = ui.global::<SwitcherData<'_>>();
    assert!(data.get_has_preview() && data.get_preview_minimized() && !data.get_preview_live());
    h.key(NamedKey::ArrowDown);
    assert!(previews(&h).is_empty() && !data.get_preview_live());
    h.fake.no_preview.set(true);
    h.key(NamedKey::ArrowDown);
    assert!(previews(&h).is_empty() && !data.get_preview_live());
}
