use super::*;
use crate::record::Choices;
use crate::toolbar::Bar;

fn setup_bar(flow: &Flow) -> Option<Choices> {
    match flow.chrome().bar {
        Some(Bar::Record(_, choices, _)) => Some(choices),
        _ => None,
    }
}

fn record_flow() -> Flow {
    let mut flow = flow();
    char_of(&mut flow, 'R');
    flow
}

#[test]
fn a_dragged_area_gets_the_setup_bar() {
    let mut flow = record_flow();
    assert_eq!(flow.chrome().strip.expect("strip").mode, Mode::Record);
    assert_eq!(drag(&mut flow, at(10, 10), at(309, 209)), Step::Stay);
    assert_eq!(setup_bar(&flow), Some(Choices::default()));
    assert_eq!(
        key_of(&mut flow, Key::Enter),
        Step::Record(rect(10, 10, 300, 200), Choices::default())
    );
}

#[test]
fn a_clicked_window_records_its_rectangle() {
    let mut flow = record_flow();
    click(&mut flow, at(150, 150));
    assert_eq!(
        flow.region(),
        Some(LastRegion::plain(rect(100, 100, 300, 200)))
    );
    assert!(setup_bar(&flow).is_some());
    assert!(flow.take_patches().is_empty(), "no window pixels");
}

#[test]
fn the_toolbar_leads_to_the_setup_of_the_selection() {
    let mut flow = flow();
    drag(&mut flow, at(10, 10), at(309, 209));
    char_of(&mut flow, 'R');
    assert!(setup_bar(&flow).is_some());
    assert_eq!(
        flow.region(),
        Some(LastRegion::plain(rect(10, 10, 300, 200)))
    );
    assert_eq!(esc(&mut flow), Step::Stay);
    assert_eq!(flow.region(), None);
}

#[test]
fn the_setup_keys_change_the_choices_which_are_remembered() {
    let mut flow = record_flow();
    drag(&mut flow, at(10, 10), at(309, 209));
    let mut wanted = Choices {
        system: false,
        ..Choices::default()
    };
    assert_eq!(char_of(&mut flow, 'S'), Step::Remember(wanted));
    wanted.microphone = true;
    assert_eq!(char_of(&mut flow, 'M'), Step::Remember(wanted));
    wanted.clicks = false;
    assert_eq!(char_of(&mut flow, 'C'), Step::Remember(wanted));
    wanted.countdown = 5;
    assert_eq!(char_of(&mut flow, 'D'), Step::Remember(wanted));
    assert_eq!(setup_bar(&flow), Some(wanted));
}

#[test]
fn the_choices_do_nothing_without_a_setup_bar() {
    let mut flow = record_flow();
    assert_eq!(flow.handle(Input::Do(Action::Microphone)), Step::Stay);
    assert_eq!(flow.handle(Input::Do(Action::RecordStart)), Step::Stay);
}

#[test]
fn a_small_area_is_refused() {
    let mut flow = record_flow();
    drag(&mut flow, at(10, 10), at(60, 309));
    assert_eq!(flow.region(), None);
    let panel = flow.chrome().panel.expect("a message");
    assert_eq!(
        panel.title,
        "Select an area of at least 64 \u{d7} 64 pixels."
    );
}

#[test]
fn an_area_over_two_screens_is_refused() {
    let mut flow = record_flow();
    drag(&mut flow, at(-200, 10), at(200, 200));
    assert_eq!(flow.region(), None);
    let panel = flow.chrome().panel.expect("a message");
    assert_eq!(panel.title, "Record one screen at a time.");
}

#[test]
fn f_switches_to_gif_where_the_sound_choices_stay_as_they_are() {
    let mut flow = record_flow();
    drag(&mut flow, at(10, 10), at(309, 209));
    let gif = Choices::default().other_format();
    assert_eq!(char_of(&mut flow, 'F'), Step::Remember(gif));
    assert_eq!(char_of(&mut flow, 'S'), Step::Remember(gif));
    assert_eq!(char_of(&mut flow, 'M'), Step::Remember(gif));
}
