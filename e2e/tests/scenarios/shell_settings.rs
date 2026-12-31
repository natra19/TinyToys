//! SH-04 to SH-10: tools, shortcuts, theme, restart and a damaged settings file.

use std::path::Path;

use crate::common::*;
use e2e::{App, Desk, Window, evidence_dir, hold_hotkey, wait_for, wait_until, windows_of};
use tt_win::input::Modifiers;
use tt_win::test_support::screenshot;

const PLAIN_KEYS: &str = "shortcut-paste-plain-keys";
const PLAIN_MESSAGE: &str = "shortcut-paste-plain-message";

/// Whether another program could register the chord with this F key.
fn is_free(number: u16) -> bool {
    hold_hotkey(CHORD, f_key(number)).is_some()
}

#[test]
#[ignore = "uses the real desktop"]
fn sh04_tool_off_releases_its_hotkeys() {
    let Some(desk) = Desk::acquire("SH-04") else {
        return;
    };
    let (app, window) = open("SH-04", &desk);
    assert!(!is_free(5), "the hotkey of Always On Top is not registered");

    let switch = "switch-always-on-top";
    window.click(&desk, switch);
    wait_saved(&app, "always_on_top", "enabled", "false");
    wait_until("the hotkey to be released", || is_free(5));
    assert_eq!(window.element(switch).toggled(), Some(false));
    wait_name(&window, "status-always-on-top", "Off");
    assert!(!is_free(6), "another tool lost its hotkey");

    window.click(&desk, switch);
    wait_saved(&app, "always_on_top", "enabled", "true");
    wait_until("the hotkey to be registered again", || !is_free(5));
}

/// Starts recording "Paste as plain text" with a real click.
fn record_plain(desk: &Desk, window: &Window) {
    go_to(desk, window, "nav-advanced-copy", PLAIN_KEYS);
    window.click(desk, PLAIN_KEYS);
    wait_value(window, PLAIN_KEYS, "Recording");
    wait_until("the recorder to have the focus", || {
        window.element(PLAIN_KEYS).has_focus()
    });
}

#[test]
#[ignore = "uses the real desktop"]
fn sh05_record_a_shortcut_with_real_keys() {
    let Some(desk) = Desk::acquire("SH-05") else {
        return;
    };
    if !is_free(11) {
        desk.skip("another program owns Ctrl+Alt+Shift+F11");
        return;
    }
    let (app, window) = open("SH-05", &desk);
    record_plain(&desk, &window);
    // recording releases the app's own hotkeys
    wait_until("the old hotkey to be released", || is_free(2));
    window.press(&desk, CHORD, f_key(11));
    wait_saved(
        &app,
        "advanced_copy",
        "plain_text_hotkey",
        "Ctrl+Alt+Shift+F11",
    );
    wait_value(&window, PLAIN_KEYS, "Set");
    wait_until("the new hotkey to be registered", || !is_free(11));
    assert!(is_free(2), "the old hotkey is still registered");
}

#[test]
#[ignore = "uses the real desktop"]
fn sh06_a_shortcut_of_another_action_is_refused() {
    let Some(desk) = Desk::acquire("SH-06") else {
        return;
    };
    let (app, window) = open("SH-06", &desk);
    record_plain(&desk, &window);
    window.press(&desk, CHORD, f_key(5));
    wait_name(&window, PLAIN_MESSAGE, "is used by Always On Top");
    let kept = saved(&app, "advanced_copy", "plain_text_hotkey");
    assert_eq!(kept.as_deref(), Some("Ctrl+Alt+Shift+F2"));
    wait_until("both hotkeys to stay registered", || {
        !is_free(2) && !is_free(5)
    });
}

#[test]
#[ignore = "uses the real desktop"]
fn sh07_a_shortcut_another_program_holds() {
    let Some(desk) = Desk::acquire("SH-07") else {
        return;
    };
    // "another program": it owns the configured popup hotkey and the default of plain paste
    let default = Modifiers {
        ctrl: false,
        win: false,
        alt: true,
        shift: true,
    };
    let _popup = hold_hotkey(CHORD, f_key(1));
    let _default = hold_hotkey(default, u16::from(b'P'));
    let (app, window) = open("SH-07", &desk);

    go_to(
        &desk,
        &window,
        "nav-advanced-copy",
        "shortcut-paste-popup-keys",
    );
    wait_name(&window, "shortcut-paste-popup-message", "is in use");

    // a held combination never reaches the recorder, so the taken one comes from Reset
    record_plain(&desk, &window);
    window.click(&desk, "shortcut-paste-plain-reset");
    wait_name(&window, PLAIN_MESSAGE, "Alt+Shift+P is in use");
    let kept = saved(&app, "advanced_copy", "plain_text_hotkey");
    assert_eq!(kept.as_deref(), Some("Ctrl+Alt+Shift+F2"));
    wait_until("the old hotkey to stay registered", || !is_free(2));
}

/// Mean brightness of the middle of the window's right half, 0 to 255.
fn brightness(window: &Window, file: &Path) -> u32 {
    screenshot(window.handle(), file).expect("screenshot");
    let decoder = png::Decoder::new(std::io::BufReader::new(
        std::fs::File::open(file).expect("png file"),
    ));
    let mut reader = decoder.read_info().expect("png");
    let mut pixels = vec![0; reader.output_buffer_size().expect("size")];
    let info = reader.next_frame(&mut pixels).expect("png frame");
    let channels = info.color_type.samples();
    let (width, height) = (info.width as usize, info.height as usize);
    let mut sum = 0u64;
    let mut count = 0u64;
    for y in height / 4..height * 3 / 4 {
        for x in width / 2..width * 9 / 10 {
            let at = (y * width + x) * channels;
            sum += pixels[at..at + 3]
                .iter()
                .map(|&c| u64::from(c))
                .sum::<u64>();
            count += 3;
        }
    }
    u32::try_from(sum / count.max(1)).unwrap_or(0)
}

#[test]
#[ignore = "uses the real desktop"]
fn sh08_theme_changes_the_window_and_is_saved() {
    let Some(desk) = Desk::acquire("SH-08") else {
        return;
    };
    let (app, window) = open("SH-08", &desk);
    go_to(&desk, &window, "nav-general", "theme-dark");
    let folder = evidence_dir();
    std::fs::create_dir_all(&folder).expect("evidence folder");
    for (id, value, dark) in [
        ("theme-dark", "dark", true),
        ("theme-light", "light", false),
    ] {
        window.click(&desk, id);
        wait_saved(&app, "general", "theme", value);
        assert_eq!(window.element(id).selected(), Some(true));
        let file = folder.join(format!("SH-08-{value}.png"));
        wait_until(&format!("a {value} window"), || {
            let level = brightness(&window, &file);
            if dark { level < 100 } else { level > 180 }
        });
    }
}

#[test]
#[ignore = "uses the real desktop"]
fn sh09_restart_keeps_the_settings() {
    let Some(desk) = Desk::acquire("SH-09") else {
        return;
    };
    let (mut app, window) = open("SH-09", &desk);
    window.click(&desk, "switch-color-picker");
    wait_saved(&app, "color_picker", "enabled", "false");
    go_to(&desk, &window, "nav-general", "switch-play-sounds");
    window.click(&desk, "switch-play-sounds");
    wait_saved(&app, "general", "play_sounds", "false");
    window.click(&desk, "theme-dark");
    wait_saved(&app, "general", "theme", "dark");

    app.restart();

    assert!(is_free(6), "a tool that is off registered its hotkey");
    assert!(!is_free(5));
    let window = app.open_settings();
    assert_eq!(window.element("switch-color-picker").toggled(), Some(false));
    window.activate(&desk);
    go_to(&desk, &window, "nav-general", "switch-play-sounds");
    assert_eq!(window.element("switch-play-sounds").toggled(), Some(false));
    assert_eq!(window.element("theme-dark").selected(), Some(true));
}

#[test]
#[ignore = "uses the real desktop"]
fn sh10_damaged_settings_give_defaults_and_keep_the_file() {
    let Some(_desk) = Desk::acquire("SH-10") else {
        return;
    };
    const DAMAGED: &str = "[general\ntheme = = dark\n";
    let app = App::launch("SH-10", DAMAGED);
    let backup = wait_for("the renamed file", || {
        std::fs::read_dir(app.data_dir())
            .ok()?
            .filter_map(Result::ok)
            .find(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                name.starts_with("settings.toml.bad-")
            })
    });
    assert_eq!(
        std::fs::read_to_string(backup.path()).ok().as_deref(),
        Some(DAMAGED)
    );
    wait_until("the notice", || {
        windows_of(app.pid())
            .iter()
            .any(|w| w.title() == "TinyToys notice")
    });
    let window = app.open_settings();
    assert_eq!(window.element("switch-advanced-copy").toggled(), Some(true));
}
