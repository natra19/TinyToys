//! SI-01 (the Overview is first and every page ends in content or a message) and SI-02 (Copy all). The tab shows this
//! PC's device names: no screenshots, no dumps, and nothing read from the window or the
//! clipboard goes into a message.

use std::collections::HashSet;

use e2e::{App, Desk, Window, wait_for, wait_until};
use tt_win::clipboard_history::{count, delete, ids, read_item};

use crate::advanced_copy::clipboard_text;
use crate::color_picker_support::keep_clipboard;
use crate::history::{history_allowed, history_enabled};
use crate::performance_support::*;

const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
/// Windows keeps 25 history entries; above this no copy is made.
const MOST_HELD: usize = 22;

const SECTIONS: [(&str, &str); 14] = [
    ("windows", "Windows"),
    ("processor", "Processor"),
    ("motherboard", "Motherboard"),
    ("memory", "Memory"),
    ("graphics", "Graphics"),
    ("displays", "Displays"),
    ("storage", "Storage"),
    ("network", "Network"),
    ("audio", "Audio"),
    ("cameras", "Cameras"),
    ("bluetooth", "Bluetooth"),
    ("battery", "Battery"),
    ("cooling", "Cooling"),
    ("problem-devices", "Problem devices"),
];

/// The window on the System info tab; `None` after a skip.
fn open_tab(desk: &Desk, app: &App) -> Option<Window> {
    let window = open_from_tray(desk, app)?;
    window.click(desk, "perf-tab-system");
    window.element("sys-page");
    // the Overview is first: its Processor tile is there, loading or loaded
    window.element("sys-tile-2");
    Some(window)
}

/// Opens each page and waits until its section has loaded or failed. Returns the titles of the
/// sections that are shown.
#[track_caller]
fn wait_sections(desk: &Desk, window: &Window) -> Vec<&'static str> {
    let mut shown = Vec::new();
    for (id, title) in SECTIONS {
        let entry = format!("sys-nav-{id}");
        // Battery alone may be left out, once it is known that there is none
        if id == "battery" && window.try_element(&entry).is_none() {
            continue;
        }
        window.click(desk, &entry);
        let has = |kind: &str| window.try_element(&format!("sys-{kind}-{id}")).is_some();
        wait_until(&format!("{title} to end"), || {
            has("row")
                || has("missing")
                || has("failed")
                || (id == "battery" && window.try_element(&entry).is_none())
        });
        if window.try_element(&entry).is_some() {
            shown.push(title);
        }
    }
    shown
}

#[test]
#[ignore = "uses the real desktop"]
fn si01_sections() {
    let Some(desk) = Desk::acquire("SI-01") else {
        return;
    };
    let app = App::launch("SI-01", &settings()).without_screenshots();
    let Some(window) = open_tab(&desk, &app) else {
        return;
    };
    let shown = wait_sections(&desk, &window);
    assert!(shown.len() >= SECTIONS.len() - 1, "a section is missing");
}

#[test]
#[ignore = "uses the real desktop"]
fn si02_copy_all() {
    let Some(desk) = Desk::acquire("SI-02") else {
        return;
    };
    let history = history_enabled();
    if history && !history_allowed(&desk) {
        return;
    }
    if history && count(TIMEOUT).expect("history count") > MOST_HELD {
        desk.skip("the clipboard history is too full");
        return;
    }
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let app = App::launch("SI-02", &settings()).without_screenshots();
    let Some(window) = open_tab(&desk, &app) else {
        return;
    };
    let shown = wait_sections(&desk, &window);
    let text = {
        let _entry = history.then(OwnEntry::watch);
        let before = tt_win::clipboard::sequence_number();
        window.click(&desk, "sys-copy-all");
        wait_until("the notice", || window.shows("System info copied"));
        wait_for("the copied report", || {
            (tt_win::clipboard::sequence_number() != before)
                .then(clipboard_text)
                .flatten()
        })
    };
    for title in &shown {
        let heading = format!("## {title}");
        assert!(text.lines().any(|line| line == heading), "no {heading}");
    }
    if let Some((line, what)) = private_looking(&text) {
        panic!("line {line} of the report looks like {what}");
    }
    assert!(!text.contains("Device name"), "the device name is copied");
    assert!(!app.log().contains("## "), "the report is in the log");
}

/// The history entry of the one copy, deleted when this is dropped.
struct OwnEntry(HashSet<String>);

impl OwnEntry {
    fn watch() -> Self {
        Self(ids(TIMEOUT).expect("history ids").into_iter().collect())
    }
}

impl Drop for OwnEntry {
    fn drop(&mut self) {
        let Some(copied) = clipboard_text().filter(|text| text.starts_with("## Windows")) else {
            return;
        };
        for id in ids(TIMEOUT).unwrap_or_default() {
            let ours = !self.0.contains(&id)
                && read_item(&id, TIMEOUT).is_ok_and(|item| item.text.as_ref() == Some(&copied));
            if ours && delete(&id, TIMEOUT).is_err() {
                println!("SI-02: WARNING: the history entry of the report was not deleted");
            }
        }
    }
}

/// The first line that looks like a MAC or IP address, a serial number or a device id, and
/// what it looks like. Version fields are dotted numbers by nature.
fn private_looking(text: &str) -> Option<(usize, &'static str)> {
    text.lines().enumerate().find_map(|(at, line)| {
        // Markdown escapes `_`
        let lower = line.to_lowercase().replace('\\', "");
        let (label, value) = lower.split_once(": ").unwrap_or(("", &lower));
        let version = label.ends_with("version") || label.ends_with("driver") || label == "- build";
        let named = [
            "model",
            "name",
            "description",
            "adapter",
            "part number",
            "firmware",
            "displays",
        ]
        .iter()
        .any(|end| label.ends_with(end));
        let what = if ["serial", "uuid", "s/n", "mac address", "ssid"]
            .iter()
            .any(|word| lower.contains(word))
        {
            "a serial number or an address"
        } else if lower.contains("ven_") || lower.contains("vid_") {
            "a device id"
        } else if words(value).any(|w| mac(w) || ipv6(w) || guid(w)) {
            "a MAC or IPv6 address or a GUID"
        } else if !version && words(value).any(ipv4) {
            "an IP address"
        } else if !named && !version && words(value).any(serial) {
            "a serial number"
        } else {
            return None;
        };
        Some((at + 1, what))
    })
}

fn words(value: &str) -> impl Iterator<Item = &str> {
    value
        .split(|c: char| c.is_whitespace() || "(),;{}[]\\".contains(c))
        .map(|word| word.trim_matches('.'))
}

fn hex(part: &str, length: usize) -> bool {
    part.len() == length && part.bytes().all(|b| b.is_ascii_hexdigit())
}

fn mac(word: &str) -> bool {
    [':', '-']
        .iter()
        .any(|&dash| word.split(dash).count() == 6 && word.split(dash).all(|p| hex(p, 2)))
}

fn ipv4(word: &str) -> bool {
    let address = word.split('/').next().unwrap_or(word);
    address.parse::<std::net::Ipv4Addr>().is_ok()
}

fn ipv6(word: &str) -> bool {
    let address = word.split(['/', '%']).next().unwrap_or(word);
    address.parse::<std::net::Ipv6Addr>().is_ok()
}

fn guid(word: &str) -> bool {
    let lengths = [8, 4, 4, 4, 12];
    word.split('-').count() == lengths.len() && word.split('-').zip(lengths).all(|(p, n)| hex(p, n))
}

fn serial(word: &str) -> bool {
    word.len() >= 10
        && word.bytes().all(|b| b.is_ascii_alphanumeric())
        && word.bytes().filter(u8::is_ascii_digit).count() >= 4
        && word.bytes().any(|b| b.is_ascii_alphabetic())
}

/// Made-up text only; needs no desktop.
#[test]
fn si02_patterns_find_what_must_not_be_copied() {
    for line in [
        "- Adapter: 00-1A-2B-3C-4D-5E",
        "- Type: 192.168.1.20",
        "- Edition: fe80::1ff:fe23:4567:890a",
        "- Maker: S3RIALNUM12345",
        "- Serial number: x",
    ] {
        assert!(private_looking(line).is_some(), "{line}");
    }
    let clean = "## Windows\n- Build: 26100.1\n- Driver version: 32.0.101.6078\n\
                 - Adapter driver: 10.0.26100.1\n- Model: MZVL21T0HCLR\n- Total: 16 GB";
    assert_eq!(private_looking(clean), None);
}
