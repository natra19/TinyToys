use super::*;

fn front(covers_monitor: bool, shell: bool, exclusive: bool) -> Event {
    Event::Foreground(Foreground {
        covers_monitor,
        shell,
        exclusive,
        monitor: None,
        pid: 0,
    })
}

fn on(rule: OverlayShow) -> Visibility {
    let mut visibility = Visibility::new(rule, false);
    visibility.handle(Event::Toggled(true));
    visibility
}

#[test]
fn hidden_until_switched_on_and_while_locked_or_disabled() {
    let mut visibility = Visibility::new(OverlayShow::Always, false);
    assert!(!visibility.shown());
    visibility.handle(Event::Toggled(true));
    assert!(visibility.shown());
    visibility.handle(Event::Locked(true));
    assert!(!visibility.shown());
    visibility.handle(Event::Locked(false));
    visibility.handle(Event::Disabled);
    assert!(!visibility.shown() && !visibility.on());
}

#[test]
fn full_screen_rule_ignores_the_desktop() {
    let mut visibility = on(OverlayShow::Fullscreen);
    assert!(!visibility.shown());
    visibility.handle(front(true, true, false));
    assert!(!visibility.shown());
    visibility.handle(front(true, false, false));
    assert!(visibility.shown());
    visibility.handle(front(false, false, false));
    assert!(!visibility.shown());
    visibility.handle(Event::Rule(OverlayShow::Always));
    assert!(visibility.shown());
}

#[test]
fn exclusive_full_screen_hides_and_tells_once_after_leaving() {
    let mut visibility = on(OverlayShow::Always);
    assert_eq!(visibility.handle(front(true, false, true)), None);
    assert!(!visibility.shown());
    assert_eq!(visibility.settings_text(), None);
    assert_eq!(visibility.handle(front(false, false, false)), Some(NOTICE));
    assert!(visibility.shown() && visibility.noticed());
    assert_eq!(visibility.settings_text(), Some(NOTICE));
    visibility.handle(front(true, false, true));
    assert_eq!(visibility.handle(front(false, false, false)), None);
    // drawn over a full screen app: the page drops the text
    visibility.handle(front(true, false, false));
    assert_eq!(visibility.settings_text(), None);
}

#[test]
fn a_notice_already_shown_in_this_run_is_not_repeated() {
    let mut visibility = Visibility::new(OverlayShow::Always, true);
    visibility.handle(Event::Toggled(true));
    visibility.handle(front(true, false, true));
    assert_eq!(visibility.handle(front(false, false, false)), None);
    assert_eq!(visibility.settings_text(), Some(NOTICE));
}

#[test]
fn the_notice_waits_while_the_session_is_locked() {
    let mut visibility = on(OverlayShow::Always);
    visibility.handle(front(true, false, true));
    visibility.handle(Event::Locked(true));
    assert_eq!(visibility.handle(front(false, false, false)), None);
    assert!(!visibility.noticed());
    assert_eq!(visibility.handle(Event::Locked(false)), Some(NOTICE));
}
