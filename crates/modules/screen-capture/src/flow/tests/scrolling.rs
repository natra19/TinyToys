use super::*;

fn scrolling_flow() -> Flow {
    let mut flow = flow();
    char_of(&mut flow, 'S');
    flow
}

#[test]
fn scrolling_entry_points_follow_the_switch() {
    let mut flow = flow();
    assert_eq!(
        crate::annotate::action("scrolling").is_some(),
        crate::SCROLLING_CAPTURE
    );
    assert_eq!(char_of(&mut flow, 'S'), Step::Stay);
    assert_eq!(
        flow.mode() == Mode::Scrolling,
        crate::SCROLLING_CAPTURE,
        "S enters scrolling mode only when the switch is on"
    );
    assert_eq!(flow.handle(Input::Do(Action::Scrolling)), Step::Stay);
    assert_eq!(flow.mode() == Mode::Scrolling, crate::SCROLLING_CAPTURE);
}

#[test]
fn releasing_a_tall_area_goes_straight_to_the_capture() {
    let mut flow = scrolling_flow();
    let step = drag(&mut flow, at(10, 10), at(309, 409));
    if !crate::SCROLLING_CAPTURE {
        assert_eq!(step, Step::Stay);
        assert_eq!(flow.mode(), Mode::Region);
        assert_eq!(
            flow.region(),
            Some(LastRegion::plain(rect(10, 10, 300, 400)))
        );
        return;
    }
    assert_eq!(step, Step::Scroll(rect(10, 10, 300, 400)));
}

#[test]
fn a_clicked_window_is_captured() {
    let mut flow = scrolling_flow();
    let step = drag(&mut flow, at(150, 150), at(150, 150));
    if !crate::SCROLLING_CAPTURE {
        assert_eq!(step, Step::Stay);
        assert_eq!(flow.mode(), Mode::Region);
        assert_eq!(
            flow.region(),
            Some(LastRegion::plain(rect(100, 100, 300, 200)))
        );
        return;
    }
    assert_eq!(step, Step::Scroll(rect(100, 100, 300, 200)));
}

#[test]
fn a_short_area_is_refused_and_picking_goes_on() {
    let mut flow = scrolling_flow();
    let step = drag(&mut flow, at(10, 10), at(309, 150));
    assert_eq!(step, Step::Stay);
    if !crate::SCROLLING_CAPTURE {
        assert_eq!(
            flow.region(),
            Some(LastRegion::plain(rect(10, 10, 300, 141)))
        );
        assert!(flow.chrome().panel.is_none());
        return;
    }
    assert_eq!(flow.region(), None);
    let chrome = flow.chrome();
    assert_eq!(
        chrome.panel.expect("a message").title,
        "Select a taller part."
    );
}

#[test]
fn a_selection_can_still_become_a_scrolling_capture() {
    let mut flow = flow();
    drag(&mut flow, at(10, 10), at(309, 409));
    let step = char_of(&mut flow, 'S');
    if !crate::SCROLLING_CAPTURE {
        assert_eq!(step, Step::Stay);
        assert_eq!(flow.handle(Input::Do(Action::Scrolling)), Step::Stay);
        return;
    }
    assert_eq!(step, Step::Scroll(rect(10, 10, 300, 400)));
}
