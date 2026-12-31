//! SR-E01 record, SR-E02 discard, SR-E05 switching off and SR-E06 a crash, while recording.
//!
//! System sound and microphone are off and there is no countdown. The bar is driven through UI
//! Automation: its own shortcuts hold the Win key, which the test machine swallows. Like the
//! other Screen Capture scenarios these need a build with the unfinished tools switched on.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use e2e::{App, Desk, has_window, hold_hotkey, notices_of, wait_until};
use tt_win::input::Modifiers;

use crate::capture_support::*;
use crate::color_picker_support::{Scene, assert_no_modifier};
use crate::common::{CHORD, SETTINGS, VK_ENTER, f_key};

const RECORD_KEY: u16 = f_key(11);

/// The app with the recordings going into its data folder.
pub fn launch_recording(scenario: &'static str) -> App {
    launch_counting_down(scenario, 0)
}

/// [`launch_recording`] with a countdown of this many seconds (0, 3 or 5).
pub fn launch_counting_down(scenario: &'static str, seconds: u32) -> App {
    let screen_capture = format!(
        "[screen_capture]\n\
         capture_hotkey = \"Ctrl+Alt+Shift+F10\"\n\
         record_hotkey = \"Ctrl+Alt+Shift+F11\"\n\
         record_system_audio = false\n\
         record_microphone = false\n\
         record_countdown = {seconds}\n"
    );
    let settings = format!("{SETTINGS}\n{screen_capture}");
    App::launch_prepared(scenario, &settings, |data| {
        // only here is the folder known
        let folder = format!("recordings_folder = '{}'\n", recordings(data).display());
        fs::create_dir_all(recordings(data)).expect("folder");
        fs::write(data.join("settings.toml"), format!("{settings}{folder}")).expect("settings");
    })
}

fn recordings(data: &Path) -> PathBuf {
    data.join("recordings")
}

/// Every file of the recordings folder, finished or not.
pub fn files(app: &App) -> Vec<PathBuf> {
    fs::read_dir(recordings(app.data_dir()))
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect()
}

#[track_caller]
pub fn one_video(app: &App) -> PathBuf {
    wait_until(
        "one finished video and nothing else",
        || matches!(files(app).as_slice(), [file] if file.extension().is_some_and(|e| e == "mp4")),
    );
    files(app).remove(0)
}

/// The length written in the movie header of an MP4 file.
pub fn movie_length(file: &Path) -> Duration {
    let bytes = fs::read(file).expect("the video");
    let at = bytes
        .windows(4)
        .position(|name| name == b"mvhd")
        .expect("a movie header")
        + 4;
    let word = |from: usize| {
        u64::from(u32::from_be_bytes(
            bytes[from..from + 4].try_into().expect("four bytes"),
        ))
    };
    // version 1 has times of 8 bytes, version 0 of 4
    let (scale, length) = if bytes[at] == 1 {
        (word(at + 20), word(at + 24) << 32 | word(at + 28))
    } else {
        (word(at + 12), word(at + 16))
    };
    assert!(scale > 0, "a time scale");
    Duration::from_millis(length * 1000 / scale)
}

#[track_caller]
pub fn press(app: &App, id: &str) {
    chrome_with(app, id).element(id).invoke();
}

/// Record mode, an area of the test window, `Record`; returns once it is recording.
#[track_caller]
pub fn record(desk: &Desk, app: &App, scene: &Scene) {
    start(desk, app, scene);
    key(desk, app, Modifiers::NONE, u16::from(b'R'));
    drag(desk, app, scene.at(20, 20), scene.at(120, 90));
    chrome_with(app, "rec-start");
    key(desk, app, Modifiers::NONE, VK_ENTER);
    wait_until("the overlays to close", || overlays(app).is_empty());
    chrome_with(app, "rec-stop");
}

/// Waits until the bar counts at least this.
#[track_caller]
pub fn wait_clock(app: &App, at_least: &str) {
    wait_until(&format!("the clock to reach {at_least}"), || {
        let time = chrome_with(app, "rec-time").element("rec-time").name();
        time.as_str() >= at_least
    });
}

/// No bar, and none of the four windows of the frame, which carry the same title.
pub fn bar_gone(app: &App) -> bool {
    !has_window(app.pid(), "TinyToys screen recording")
}

#[test]
#[ignore = "uses the real desktop"]
fn sr_e01_record_pause_resume_stop() {
    let Some(desk) = Desk::acquire("SR-E01") else {
        return;
    };
    let scene = Scene::open();
    let app = launch_recording("SR-E01");
    let began = Instant::now();

    record(&desk, &app, &scene);
    wait_clock(&app, "00:02");
    press(&app, "rec-pause");
    let pause = Duration::from_secs(4);
    // the length of the pause is what is tested
    thread::sleep(pause);
    press(&app, "rec-pause");
    wait_clock(&app, "00:03");
    press(&app, "rec-stop");

    let video = one_video(&app);
    let whole = began.elapsed();
    let length = movie_length(&video);
    assert!(length >= Duration::from_secs(2), "{length:?}");
    assert!(length + pause <= whole, "{length:?} of {whole:?}");
    chrome_with(&app, "rec-card");
    wait_until("the bar to go", || bar_gone(&app));
    assert_log_private(&app);
    assert_no_modifier();
}

#[test]
#[ignore = "uses the real desktop"]
fn sr_e02_discard() {
    let Some(desk) = Desk::acquire("SR-E02") else {
        return;
    };
    let scene = Scene::open();
    let app = launch_recording("SR-E02");

    record(&desk, &app, &scene);
    wait_clock(&app, "00:01");
    press(&app, "rec-discard");
    press(&app, "rec-confirm");

    wait_until("the bar to go", || bar_gone(&app));
    wait_until("no file", || files(&app).is_empty());
    assert_log_private(&app);
    assert_no_modifier();
}

#[test]
#[ignore = "uses the real desktop"]
fn sr_e05_switched_off_while_recording() {
    let Some(desk) = Desk::acquire("SR-E05") else {
        return;
    };
    let scene = Scene::open();
    let app = launch_recording("SR-E05");
    let window = app.open_settings();

    record(&desk, &app, &scene);
    wait_clock(&app, "00:02");
    window.element("switch-screen-capture").toggle();

    wait_until("the bar to go", || bar_gone(&app));
    let length = movie_length(&one_video(&app));
    assert!(length >= Duration::from_secs(1), "{length:?}");
    wait_until("the shortcuts to be free", || {
        [f_key(10), RECORD_KEY]
            .into_iter()
            .all(|key| hold_hotkey(CHORD, key).is_some())
    });
    assert_log_private(&app);
    assert_no_modifier();
}

#[test]
#[ignore = "uses the real desktop"]
fn sr_e06_killed_while_recording() {
    let Some(desk) = Desk::acquire("SR-E06") else {
        return;
    };
    let scene = Scene::open();
    let mut app = launch_recording("SR-E06");

    record(&desk, &app, &scene);
    // long enough for a part of the file to be playable
    wait_clock(&app, "00:05");
    app.kill();
    app.start_again();

    wait_until("the notice about the interrupted recording", || {
        notices_of(app.pid())
            .iter()
            .any(|notice| notice.shows("An interrupted recording was kept."))
    });
    let length = movie_length(&one_video(&app));
    assert!(length >= Duration::from_secs(1), "{length:?}");
    assert_log_private(&app);
    assert_no_modifier();
}
