use std::fs;
use std::time::{Duration, UNIX_EPOCH};

use tempfile::TempDir;

use super::*;

/// Every key of every spec with its default, as literals.
const SPEC_DEFAULTS: &str = r##"
hotkey_defaults = 2
[general]
start_with_windows = false
theme = "system"
play_sounds = true
open_hotkey = "Alt+Shift+Space"

[advanced_copy]
enabled = true
popup_hotkey = "Alt+Shift+V"
plain_text_hotkey = "Alt+Shift+P"
markdown_hotkey = ""
json_hotkey = ""
no_line_breaks_paste_hotkey = ""
txt_file_hotkey = ""
html_file_hotkey = ""
png_file_hotkey = ""
append_copy_hotkey = "Alt+Shift+C"
copy_no_line_breaks_hotkey = "Alt+Shift+X"
clear_collection_hotkey = ""
append_separator = "\r\n"
restore_clipboard = true
restore_delay_ms = 500
copy_timeout_ms = 1000

[desk_notes]
enabled = true
new_note_hotkey = "Alt+Shift+N"
clipboard_note_hotkey = "Alt+Shift+B"
toggle_all_hotkey = "Alt+Shift+H"
new_checklist_hotkey = ""
all_notes_hotkey = ""
default_color = "straw"
default_text_size = 14
trash_days = 30

[always_on_top]
enabled = true
toggle_hotkey = "Alt+Shift+T"
show_border = true
border_color = "tool"
border_thickness = 2
play_sound = true
excluded_apps = ["Taskmgr.exe"]

[color_picker]
enabled = true
pick_hotkey = "Win+Shift+X"
format = "hex"
after_pick = "copy"
history_size = 12

[awake]
enabled = true
last_mode = "indefinite"
duration_minutes = 60
until_time = "18:00"
keep_screen_on = true
toggle_hotkey = ""

[converter]
enabled = true
open_hotkey = ""
last_tab = "units"
time_mode = "instant"
category = "length"
units = {}
places = []
home = 0
work_start = 9
work_end = 17

[compare_format]
enabled = true
open_hotkey = ""
tab = "format"
indent = "2"
output_view = "text"
diff_view = "side-by-side"
whitespace = "keep"
ignore_case = false
ignore_line_endings = true
collapse_unchanged = true
window_width = 1000
window_height = 680

[quick_access]
enabled = true
open_hotkey = "Alt+Space"
show_tools = true
recent_enabled = true

[window_switcher]
enabled = true
open_hotkey = "Alt+`"
layout = "list"
show_tabs = true
use_alt_tab = false

[performance]
enabled = true
open_hotkey = "Alt+Shift+M"
update_seconds = 1
group_by_app = true
last_tab = "processes"
window_width = 960
window_height = 640
firmware_thermal_zones = false
vendor_disk_queries = false
fps_added_by_app = false
record_history = false
history_days = 7

[performance.overlay]
toggle_hotkey = "Alt+Shift+O"
layout = "compact"
metrics = ["fps", "cpu", "cpu_temp", "gpu", "gpu_temp", "ram"]
order = ["fps", "cpu", "cpu_temp", "gpu", "gpu_temp", "ram", "frametime", "low1", "cpu_power", "gpu_power", "vram", "net", "fan", "battery"]
graphs = ["fps", "cpu", "cpu_temp", "gpu", "gpu_temp", "ram", "frametime", "low1", "cpu_power", "gpu_power", "vram", "net", "fan", "battery"]
graph_style = "line"
history_seconds = 30
background = "panel"
opacity = 85
size = "medium"
accent = "metric"
labels = "text"
corner = "top-left"
offset_x = 0
offset_y = 0
monitor = "active"
show = "always"

[screen_capture]
enabled = true
capture_hotkey = "Win+Shift+Z"
repeat_hotkey = ""
card_hotkey = ""
use_windows_keys = false
windows_keys_asked = false
capture_window_hotkey = ""
show_card = true
auto_save = false
screenshots_folder = ""
ocr_language = ""
record_hotkey = "Win+Shift+E"
recordings_folder = ""
record_format = "mp4"
frame_rate = 30
record_system_audio = true
record_microphone = false
record_clicks = true
record_countdown = 3

[http_client]
enabled = true
open_hotkey = ""
collections_folder = ""
timeout_seconds = 30
follow_redirects = true
proxy = "system"
proxy_address = ""
history = true
history_entries = 500
history_bodies = false
window_width = 1100
window_height = 720
split = 50
sidebar = true
"##;

fn store(folder: &TempDir) -> SettingsStore {
    SettingsStore::new(folder.path().join("settings.toml"))
}

fn load_text(text: &str) -> (TempDir, Loaded) {
    let folder = TempDir::new().expect("temp dir");
    let store = store(&folder);
    fs::write(store.path(), text).expect("write");
    let loaded = store.load(UNIX_EPOCH).expect("loads");
    (folder, loaded)
}

fn invalid_keys(loaded: &Loaded) -> Vec<&str> {
    loaded
        .warnings
        .iter()
        .map(|warning| match warning {
            SettingsWarning::InvalidValue { key } => key.as_str(),
            SettingsWarning::InvalidFile { .. } => "<file>",
            SettingsWarning::ShiftInSwitcherHotkey => "<shift>",
        })
        .collect()
}

#[test]
fn defaults_match_every_spec_literal() {
    let expected: toml::Table = SPEC_DEFAULTS.parse().expect("valid");
    let actual = load::to_document(&Settings::default()).expect("encodes");
    assert_eq!(actual, expected);

    let (_folder, loaded) = load_text(SPEC_DEFAULTS);
    assert_eq!(loaded.warnings, []);
    assert_eq!(
        load::to_document(&loaded.settings).expect("encodes"),
        expected
    );
    assert_eq!(loaded.settings.always_on_top, AlwaysOnTop::default());
}

#[test]
fn fallback_hotkeys_match_the_specs() {
    assert_eq!(
        General::open_hotkey_fallback().to_string(),
        "Ctrl+Alt+Shift+Space"
    );
    assert_eq!(
        AdvancedCopy::popup_hotkey_fallback().to_string(),
        "Ctrl+Alt+V"
    );
    assert_eq!(
        AlwaysOnTop::toggle_hotkey_fallback().to_string(),
        "Ctrl+Alt+T"
    );
    assert_eq!(
        ColorPicker::pick_hotkey_fallback().to_string(),
        "Ctrl+Alt+X"
    );
}

#[test]
fn general_open_hotkey_defaults_when_missing_and_keeps_cleared() {
    // Missing key gets the default.
    let (_folder, loaded) = load_text("[general]\ntheme = \"dark\"\n");
    assert_eq!(loaded.warnings, []);
    assert_eq!(
        loaded.settings.general.open_hotkey.map(|h| h.to_string()),
        Some("Alt+Shift+Space".to_owned())
    );

    // Cleared value ("") is kept across load and save.
    let (folder, loaded) = load_text("[general]\nopen_hotkey = \"\"\n");
    assert_eq!(loaded.warnings, []);
    assert_eq!(loaded.settings.general.open_hotkey, None);
    store(&folder).save(&loaded.settings).expect("saves");
    let reloaded = store(&folder).load(UNIX_EPOCH).expect("reloads");
    assert_eq!(reloaded.warnings, []);
    assert_eq!(reloaded.settings.general.open_hotkey, None);
}

#[test]
fn missing_file_and_missing_keys_give_defaults() {
    let folder = TempDir::new().expect("temp dir");
    let loaded = store(&folder).load(UNIX_EPOCH).expect("loads");
    assert_eq!(loaded.settings, Settings::default());
    assert_eq!(loaded.warnings, []);
    assert!(!store(&folder).path().exists());

    let (_folder, loaded) = load_text("[awake]\nduration_minutes = 5\n");
    assert_eq!(loaded.settings.awake.duration_minutes, 5);
    assert_eq!(loaded.settings.awake.until_time.to_string(), "18:00");
    assert_eq!(loaded.settings.general, General::default());
    assert_eq!(loaded.warnings, []);
}

#[test]
fn a_bad_value_costs_only_its_own_key() {
    for (table, key, value) in [
        ("general", "theme", "\"blue\""),
        ("general", "play_sounds", "1"),
        ("advanced_copy", "popup_hotkey", "\"Shift+A\""),
        ("advanced_copy", "restore_delay_ms", "99"),
        ("advanced_copy", "copy_timeout_ms", "5001"),
        ("advanced_copy", "append_separator", "3"),
        ("desk_notes", "default_color", "\"red\""),
        ("desk_notes", "default_text_size", "25"),
        ("desk_notes", "trash_days", "0"),
        ("always_on_top", "border_color", "\"#12345\""),
        ("always_on_top", "border_thickness", "9"),
        ("always_on_top", "excluded_apps", "[1]"),
        ("color_picker", "format", "\"cmyk\""),
        ("color_picker", "history_size", "49"),
        ("color_picker", "history_size", "-1"),
        ("awake", "duration_minutes", "1441"),
        ("awake", "until_time", "\"24:00\""),
        ("awake", "until_time", "\"7:00\""),
        ("awake", "keep_screen_on", "\"yes\""),
    ] {
        let (_folder, loaded) = load_text(&format!("[{table}]\n{key} = {value}\n"));
        assert_eq!(invalid_keys(&loaded), [format!("{table}.{key}")], "{value}");
        let actual = load::to_document(&loaded.settings).expect("encodes");
        let default = load::to_document(&Settings::default()).expect("encodes");
        assert_eq!(actual[table][key], default[table][key], "{table}.{key}");
    }
}

#[test]
fn the_rest_of_the_file_still_loads_and_warnings_hold_no_value() {
    let (_folder, loaded) = load_text(
        "awake = 5\n[color_picker]\nformat = \"secret\"\nhistory_size = 0\n\
         after_pick = \"details\"\n",
    );
    assert_eq!(invalid_keys(&loaded), ["color_picker.format", "awake"]);
    assert_eq!(loaded.settings.color_picker.history_size, 0);
    assert_eq!(loaded.settings.color_picker.after_pick, AfterPick::Details);
    assert!(!format!("{:?}", loaded.warnings).contains("secret"));
}

#[test]
fn changes_round_trip() {
    let folder = TempDir::new().expect("temp dir");
    let store = store(&folder);
    let mut settings = Settings::default();
    settings.set_enabled(crate::ModuleId::Awake, false);
    settings.general.theme = Theme::Dark;
    settings.advanced_copy.popup_hotkey = None;
    settings.advanced_copy.json_hotkey = Some("Alt+F9".parse().expect("valid"));
    settings.advanced_copy.append_separator = "\n\t\"".to_owned();
    settings.desk_notes.default_color = NoteColor::Lilac;
    settings.always_on_top.border_color = "#2f6feb".parse().expect("valid");
    settings.always_on_top.excluded_apps = Vec::new();
    settings.awake.last_mode = AwakeMode::Until;
    settings.awake.until_time = TimeOfDay::new(7, 5).expect("valid");

    store.save(&settings).expect("saves");
    let loaded = store.load(UNIX_EPOCH).expect("loads");

    assert_eq!(loaded.warnings, []);
    assert!(!loaded.settings.is_enabled(crate::ModuleId::Awake));
    assert_eq!(
        load::to_document(&loaded.settings).expect("encodes"),
        load::to_document(&settings).expect("encodes")
    );
    assert_eq!(
        loaded.settings.always_on_top.border_color.to_string(),
        "#2F6FEB"
    );
}

#[test]
fn unknown_keys_and_tables_survive_load_and_save() {
    let (folder, mut loaded) = load_text(
        "top = 1\n[awake]\nfuture = \"kept\"\nduration_minutes = 0\n\
         [later_tool]\nitems = [1, 2]\n[later_tool.sub]\nflag = true\n",
    );
    loaded.settings.awake.keep_screen_on = false;
    store(&folder).save(&loaded.settings).expect("saves");

    let text = fs::read_to_string(store(&folder).path()).expect("read");
    let saved: toml::Table = text.parse().expect("valid");
    assert_eq!(saved["top"].as_integer(), Some(1));
    assert_eq!(saved["awake"]["future"].as_str(), Some("kept"));
    assert_eq!(saved["awake"]["duration_minutes"].as_integer(), Some(60));
    assert_eq!(saved["awake"]["keep_screen_on"].as_bool(), Some(false));
    assert_eq!(saved["later_tool"]["items"][1].as_integer(), Some(2));
    assert_eq!(saved["later_tool"]["sub"]["flag"].as_bool(), Some(true));
}

#[test]
fn a_utf8_byte_order_mark_is_accepted() {
    let (_folder, loaded) = load_text("\u{feff}[general]\ntheme = \"dark\"\n");
    assert_eq!(loaded.warnings, []);
    assert_eq!(loaded.settings.general.theme, Theme::Dark);
}

#[test]
fn a_corrupt_file_is_kept_aside_and_never_overwritten() {
    let folder = TempDir::new().expect("temp dir");
    let store = store(&folder);
    let now = UNIX_EPOCH + Duration::from_secs(42);
    let expected = ["settings.toml.bad-42", "settings.toml.bad-42-1"];
    for (content, name) in [&b"not = [toml"[..], &[0xFF, 0xFE, 0x00]]
        .iter()
        .zip(expected)
    {
        fs::write(store.path(), content).expect("write");
        let loaded = store.load(now).expect("loads");
        let backup = folder.path().join(name);
        assert_eq!(loaded.settings, Settings::default());
        assert_eq!(
            loaded.warnings,
            [SettingsWarning::InvalidFile {
                backup: backup.clone()
            }]
        );
        assert_eq!(fs::read(backup).expect("read"), *content);
        assert!(!store.path().exists());
    }
}

#[test]
fn an_unreadable_file_is_an_error_and_stays() {
    let folder = TempDir::new().expect("temp dir");
    let store = store(&folder);
    fs::create_dir(store.path()).expect("a folder where the file should be");
    assert!(matches!(
        store.load(UNIX_EPOCH),
        Err(SettingsError::Read(_))
    ));
    assert!(store.path().is_dir());
}

#[test]
fn save_creates_the_folder_and_leaves_no_temporary_file() {
    let folder = TempDir::new().expect("temp dir");
    let store = SettingsStore::new(folder.path().join("new").join("settings.toml"));
    store.save(&Settings::default()).expect("saves");
    store.save(&Settings::default()).expect("replaces");
    let names: Vec<_> = fs::read_dir(folder.path().join("new"))
        .expect("read dir")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(names, ["settings.toml"]);
}

#[test]
fn invalid_values_are_copied_aside_before_anything_is_saved() {
    let folder = TempDir::new().expect("temp folder");
    let text = "[advanced_copy]\nrestore_delay_ms = 50\n";
    let file = folder.path().join("settings.toml");
    std::fs::write(&file, text).expect("write");
    let now = std::time::UNIX_EPOCH + std::time::Duration::from_secs(7);
    let loaded = store(&folder).load(now).expect("loads");
    store(&folder).save(&loaded.settings).expect("saves");
    let kept = std::fs::read_to_string(folder.path().join("settings.toml.bad-7"));
    assert_eq!(kept.expect("backup"), text);
}

#[test]
fn reset_keeps_the_record_of_the_group_change() {
    let text = "[performance]\nfps_added_by_app = true\ngroup_by_app = false\n";
    let (folder, mut loaded) = load_text(text);
    loaded.settings.reset();
    assert!(loaded.settings.performance.group_by_app);
    store(&folder).save(&loaded.settings).expect("saves");
    let text = std::fs::read_to_string(folder.path().join("settings.toml")).expect("read");
    assert!(text.contains("fps_added_by_app = true"), "{text}");
}

#[test]
fn reset_keeps_keys_this_version_does_not_know() {
    let (folder, mut loaded) = load_text("[later]\nkey = 1\n[general]\nplay_sounds = false\n");
    loaded.settings.reset();
    assert!(loaded.settings.general.play_sounds);
    store(&folder).save(&loaded.settings).expect("saves");
    let text = std::fs::read_to_string(folder.path().join("settings.toml")).expect("read");
    assert!(text.contains("[later]") && text.contains("key = 1"));
}

#[test]
fn reset_keeps_the_windows_keys_answer_and_leaves_them_off() {
    let (folder, mut loaded) = load_text(
        "[screen_capture]\nuse_windows_keys = true\nwindows_keys_asked = true\nauto_save = true\n",
    );
    loaded.settings.reset();
    assert!(!loaded.settings.screen_capture.use_windows_keys);
    assert!(loaded.settings.screen_capture.windows_keys_asked);
    assert!(!loaded.settings.screen_capture.auto_save);
    store(&folder).save(&loaded.settings).expect("saves");
    let reloaded = store(&folder).load(UNIX_EPOCH).expect("reloads");
    assert!(!reloaded.settings.screen_capture.use_windows_keys);
    assert!(reloaded.settings.screen_capture.windows_keys_asked);

    // An unanswered fresh file stays unanswered and off after reset.
    let mut fresh = Settings::default();
    fresh.reset();
    assert!(!fresh.screen_capture.use_windows_keys);
    assert!(!fresh.screen_capture.windows_keys_asked);
}
