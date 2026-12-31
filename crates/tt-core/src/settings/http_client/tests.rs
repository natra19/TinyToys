use std::fs;
use std::time::SystemTime;

use super::*;
use crate::settings::{Settings, SettingsStore, SettingsWarning};

fn load(text: &str) -> (tempfile::TempDir, SettingsStore, Settings, Vec<String>) {
    let folder = tempfile::tempdir().expect("temporary folder");
    let path = folder.path().join("settings.toml");
    fs::write(&path, text).expect("write");
    let store = SettingsStore::new(path);
    let loaded = store.load(SystemTime::UNIX_EPOCH).expect("load");
    let keys = loaded
        .warnings
        .into_iter()
        .map(|warning| match warning {
            SettingsWarning::InvalidValue { key } => key,
            SettingsWarning::InvalidFile { .. } => "file".to_owned(),
            SettingsWarning::ShiftInSwitcherHotkey => "shift".to_owned(),
        })
        .collect();
    (folder, store, loaded.settings, keys)
}

#[test]
fn an_old_file_loads_with_the_defaults_and_gains_the_table() {
    let (_folder, store, settings, warnings) = load("[awake]\nenabled = false\n");
    assert_eq!(settings.http_client, HttpClient::default());
    assert!(!settings.awake.enabled && warnings.is_empty());
    store.save(&settings).expect("save");
    let again = store.load(SystemTime::UNIX_EPOCH).expect("load");
    assert_eq!(again.settings.http_client, HttpClient::default());
    assert!(!again.settings.awake.enabled && again.warnings.is_empty());
}

#[test]
fn chosen_values_round_trip() {
    let (_folder, store, mut settings, _) = load("");
    settings.http_client = HttpClient {
        enabled: false,
        open_hotkey: Some("Ctrl+Alt+1".parse().expect("hotkey")),
        collections_folder: r"D:\Collections".to_owned(),
        timeout_seconds: 3600,
        follow_redirects: false,
        proxy: ProxyMode::Manual,
        proxy_address: "127.0.0.1:8080".to_owned(),
        history: false,
        history_entries: 50,
        history_bodies: true,
        window_width: 800,
        window_height: 520,
        split: 90,
        sidebar: false,
    };
    store.save(&settings).expect("save");
    let again = store.load(SystemTime::UNIX_EPOCH).expect("load");
    assert_eq!(again.settings.http_client, settings.http_client);
    assert!(again.warnings.is_empty());
}

#[test]
fn a_bad_value_costs_only_its_own_key() {
    for (key, value) in [
        ("open_hotkey", "\"Shift+A\""),
        ("timeout_seconds", "0"),
        ("timeout_seconds", "3601"),
        ("proxy", "\"pac\""),
        ("history_entries", "49"),
        ("history_entries", "5001"),
        ("window_width", "799"),
        ("window_height", "519"),
        ("split", "9"),
        ("split", "91"),
    ] {
        let text = format!("[http_client]\nhistory_bodies = true\n{key} = {value}\n");
        let (_folder, _store, settings, warnings) = load(&text);
        assert_eq!(warnings, [format!("http_client.{key}")], "{value}");
        let expected = HttpClient {
            history_bodies: true,
            ..HttpClient::default()
        };
        assert_eq!(settings.http_client, expected, "{key} = {value}");
    }
}

#[test]
fn only_a_server_and_port_is_a_proxy_address() {
    for address in [
        "",
        "proxy:8080",
        "http://10.0.0.1:1",
        "HTTP://a_b-c.d:65535",
        "[::1]:8080",
        "http://[fe80::1]:3128",
    ] {
        assert!(HttpClient::takes_proxy_address(address), "{address}");
    }
    for address in [
        "proxy",
        "user:password@proxy:8080",
        "http://user@proxy:8080",
        "https://proxy:8080",
        "socks=proxy:8080",
        "a:1;b:2",
        "proxy:8080/",
        "::1:8080",
        "[nonsense]:80",
        "host:0",
        "host:65536",
        "host:+80",
        " proxy:80",
    ] {
        assert!(!HttpClient::takes_proxy_address(address), "{address}");
    }
}

#[test]
fn a_proxy_address_with_a_password_is_not_loaded_nor_saved_back() {
    let (_folder, store, settings, warnings) =
        load("[http_client]\nproxy_address = \"http://me:pw@proxy:8080\"\n");
    assert_eq!(settings.http_client.proxy_address, "");
    assert_eq!(warnings, ["http_client.proxy_address"]);
    store.save(&settings).expect("save");
    let saved = fs::read_to_string(store.path()).expect("read");
    assert!(!saved.contains("me:pw"), "{saved}");
}
