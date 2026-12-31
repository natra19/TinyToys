//! Every state of the Time zones tab through the software renderer; `TT_SHOTS=<folder>` writes
//! the PNG files.

use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};
use tt_core::settings::{ConverterTab, Place};

use super::super::render_tests::Screen;
use crate::module::tests::settle;
use crate::ui::{ZoneCommand, ZonesData};

const DEFAULT: [(&str, &str); 3] = [
    ("Hanoi", "Asia/Ho_Chi_Minh"),
    ("London", "Europe/London"),
    ("New York City", "America/New_York"),
];
const FOUR: [(&str, &str); 4] = [
    ("Hanoi", "Asia/Ho_Chi_Minh"),
    ("London", "Europe/London"),
    ("Dubai", "Asia/Dubai"),
    ("Kolkata", "Asia/Kolkata"),
];
const TWELVE: [(&str, &str); 12] = [
    ("Hanoi", "Asia/Ho_Chi_Minh"),
    ("London", "Europe/London"),
    ("Dubai", "Asia/Dubai"),
    ("Kolkata", "Asia/Kolkata"),
    ("New York City", "America/New_York"),
    ("Kathmandu", "Asia/Kathmandu"),
    ("Tokyo", "Asia/Tokyo"),
    ("Sydney", "Australia/Sydney"),
    ("Paris", "Europe/Paris"),
    ("Sao Paulo", "America/Sao_Paulo"),
    ("Honolulu", "Pacific/Honolulu"),
    ("Auckland", "Pacific/Auckland"),
];
/// Thursday 14:00 in Hanoi.
const THURSDAY: &str = "2027-03-18T07:00:00Z";

fn open(dark: bool, places: &[(&str, &str)], now: &str) -> Screen {
    let screen = Screen::with(dark, |settings, desktop| {
        settings.converter.last_tab = ConverterTab::Zones;
        settings.converter.places = places
            .iter()
            .map(|(name, zone)| Place {
                name: (*name).into(),
                zone: (*zone).into(),
            })
            .collect();
        desktop.now.set(now.parse().expect("time"));
    });
    // makes the elements; no picture of its own
    screen.draw("", 760, 540, 1.0);
    screen
}

fn data(screen: &Screen, run: impl FnOnce(&ZonesData<'_>)) {
    let ui = screen.setup.ui();
    run(&ui.global::<ZonesData<'_>>());
    settle();
}

fn command(screen: &Screen, command: ZoneCommand) {
    data(screen, |d| d.invoke_command(command));
}

fn key(screen: &Screen, key: Key) {
    let ui = screen.setup.ui();
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: key.into() });
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text: key.into() });
    settle();
}

fn hover(screen: &Screen, x: f32, y: f32) {
    let ui = screen.setup.ui();
    ui.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(x, y),
    });
    settle();
}

fn click(screen: &Screen, x: f32, y: f32) {
    let ui = screen.setup.ui();
    let position = LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    ui.window()
        .dispatch_event(WindowEvent::PointerPressed { position, button });
    ui.window()
        .dispatch_event(WindowEvent::PointerReleased { position, button });
    settle();
}

fn typed(screen: &Screen, date: &str, time: &str) {
    data(screen, |d| {
        d.set_date(date.into());
        d.invoke_date_edited();
        d.set_time(time.into());
        d.invoke_time_edited();
        d.invoke_commit();
    });
}

fn pictures(dark: bool) {
    // the prototype's picture: four places, London selected
    let screen = open(dark, &FOUR, THURSDAY);
    command(&screen, ZoneCommand::SelectNext);
    screen.both("zones-four");
    drop(screen);
}

fn states(dark: bool) {
    let screen = open(dark, &DEFAULT, THURSDAY);
    screen.both("zones-default");
    screen.draw("zones-default-150", 760, 540, 1.5);
    key(&screen, Key::DownArrow);
    screen.both("zones-keyboard-focus");
    hover(&screen, 300.0, 310.0);
    screen.draw("zones-hover", 760, 540, 1.0);
    data(&screen, |d| d.set_help_open(true));
    screen.both("zones-help");
    data(&screen, |d| d.set_help_open(false));
    command(&screen, ZoneCommand::Remove);
    screen.both("zones-undo-toast");
    drop(screen);
}

fn dropdown(dark: bool) {
    let screen = open(dark, &DEFAULT, THURSDAY);
    screen.draw("zones-dropdown-closed", 640, 440, 1.0);
    screen.setup.click("place-add");
    screen.both("zones-dropdown-browse");
    data(&screen, |d| {
        d.set_query("san".into());
        d.invoke_filter("san".into());
    });
    screen.both("zones-dropdown-filter");
    for (name, query) in [
        ("zones-dropdown-added", "london"),
        ("zones-dropdown-offset", "+7"),
        ("zones-dropdown-abbreviation", "cet"),
        ("zones-dropdown-none", "zzzz"),
    ] {
        data(&screen, |d| {
            d.set_query(query.into());
            d.invoke_filter(query.into());
        });
        screen.both(name);
    }
}

fn days(dark: bool) {
    let screen = open(dark, &DEFAULT[..1], THURSDAY);
    screen.both("zones-one");
    drop(screen);
}

fn edges(dark: bool) {
    let screen = open(dark, &TWELVE, THURSDAY);
    screen.both("zones-twelve");
    for _ in 0..11 {
        command(&screen, ZoneCommand::SelectNext);
    }
    screen.both("zones-twelve-last");
}

fn no_overlap(dark: bool) {
    let places = [DEFAULT[0], ("Honolulu", "Pacific/Honolulu"), DEFAULT[1]];
    let screen = open(dark, &places, THURSDAY);
    screen.both("zones-no-overlap");
}

fn weekend(dark: bool) {
    let screen = open(dark, &FOUR, "2027-03-20T03:00:00Z");
    screen.both("zones-weekend");
}

fn half_hours(dark: bool) {
    let places = [
        DEFAULT[0],
        ("Kathmandu", "Asia/Kathmandu"),
        ("Kolkata", "Asia/Kolkata"),
        ("Adelaide", "Australia/Adelaide"),
    ];
    let screen = open(dark, &places, THURSDAY);
    screen.both("zones-half-hour");
}

fn long_names(dark: bool) {
    let places = [
        ("Santiago de los Caballeros", "America/Santo_Domingo"),
        ("Santa Cruz de la Sierra", "America/La_Paz"),
        ("Thành phố Hồ Chí Minh, Việt Nam", "Asia/Ho_Chi_Minh"),
    ];
    let screen = open(dark, &places, THURSDAY);
    screen.both("zones-long-names");
}

fn clock_changes(dark: bool) {
    let places = [DEFAULT[2], DEFAULT[1], DEFAULT[0]];
    let screen = open(dark, &places, "2027-03-14T12:00:00Z");
    screen.both("zones-23-hours");
    typed(&screen, "2027-03-14", "02:30");
    screen.both("zones-gap-banner");
    typed(&screen, "2027-11-07", "01:30");
    screen.both("zones-overlap-banner");
    data(&screen, |d| d.invoke_answer(0));
    screen.both("zones-25-hours");
    typed(&screen, "2027-13-40", "1");
    screen.draw("zones-bad-fields", 760, 540, 1.0);
}

fn pointer(dark: bool) {
    let screen = open(dark, &DEFAULT, THURSDAY);
    click(&screen, 400.0, 250.0);
    screen.draw("zones-after-click", 760, 540, 1.0);
}

macro_rules! scenes {
    ($($light:ident $dark:ident $run:ident;)*) => {$(
        #[test]
        fn $light() {
            $run(false);
        }
        #[test]
        fn $dark() {
            $run(true);
        }
    )*};
}

scenes! {
    pictures_light pictures_dark pictures;
    states_light states_dark states;
    dropdown_light dropdown_dark dropdown;
    one_light one_dark days;
    twelve_light twelve_dark edges;
    no_overlap_light no_overlap_dark no_overlap;
    weekend_light weekend_dark weekend;
    half_light half_dark half_hours;
    long_light long_dark long_names;
    changes_light changes_dark clock_changes;
    pointer_light pointer_dark pointer;
}
