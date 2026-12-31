use super::*;
use crate::assemble::Origin;
use crate::model::{ApiKeyPlacement, SecretValue};
use crate::store::local::{
    LocalStore, Notice, OriginDecision, Protector, RequestLocal, SecretName, Secrets, Sent, Source,
    State, Tab, Tabs,
};
use crate::store::trust::CollectionKey;

const MARKER: &str = "marker-secret-93a1";

/// Stands in for DPAPI: enough that the marker is not found in the bytes.
struct Scramble;

impl Protector for Scramble {
    fn protect(&self, plain: &[u8]) -> io::Result<Vec<u8>> {
        let mut out = b"SC".to_vec();
        out.extend(plain.iter().map(|b| b ^ 0x5a));
        Ok(out)
    }

    fn unprotect(&self, protected: &[u8]) -> io::Result<Vec<u8>> {
        let body = protected
            .strip_prefix(b"SC")
            .ok_or(io::ErrorKind::InvalidData)?;
        Ok(body.iter().map(|b| b ^ 0x5a).collect())
    }
}

fn store() -> (tempfile::TempDir, LocalStore<Scramble>) {
    let temporary = tempfile::tempdir().expect("folder");
    let store = LocalStore::new(temporary.path().join("http"), Scramble);
    (temporary, store)
}

fn origin(host: &str) -> Origin {
    Origin {
        https: true,
        host: host.to_owned(),
        port: 443,
    }
}

fn key(root: &str) -> CollectionKey {
    CollectionKey::new("an-id", Path::new(root)).expect("key")
}

fn password() -> SecretName {
    SecretName::Auth("0123456789abcdef".to_owned())
}

fn no_marker_on_disk(folder: &Path) {
    for name in listing(folder) {
        let Ok(bytes) = fs::read(folder.join(&name)) else {
            continue;
        };
        assert!(
            !bytes.windows(MARKER.len()).any(|w| w == MARKER.as_bytes()),
            "{name}"
        );
    }
}

#[test]
fn secrets_tabs_and_history_hold_no_readable_secret() {
    let (temporary, store) = store();
    let mut secrets = Secrets::default();
    secrets.set(&key(r"C:\c"), password(), MARKER, true, Source::Typed);
    store.save_secrets(&secrets).expect("secrets");
    store.save_cookies(MARKER.as_bytes()).expect("cookies");

    let mut secret = request("a");
    secret.auth = Auth::Bearer {
        token: SecretValue::Template(MARKER.to_owned()),
    };
    secret.headers = vec![row("Authorization", MARKER)];
    secret.url = format!("https://example.test/?api_key={MARKER}");
    let tabs = Tabs {
        active: 0,
        tabs: vec![Tab {
            collection: None,
            path: None,
            stamp: Some(Stamp::of(b"x")),
            preview: false,
            unsaved: true,
            request: secret.clone(),
            local: RequestLocal::default(),
        }],
    };
    store.save_tabs(&tabs).expect("tabs");
    store
        .add_history(
            &Sent {
                when_ms: 1,
                request: &secret,
                api_key: Some(("k", ApiKeyPlacement::Query)),
                status: Some(200),
                duration_ms: 2,
                size: 3,
                body: Some(MARKER.as_bytes()),
            },
            10,
        )
        .expect("history");

    no_marker_on_disk(temporary.path());
    let debug = format!("{secrets:?} {tabs:?} {:?}", store.load_history().value);
    assert!(!debug.contains(MARKER));

    let loaded = store.load_secrets().value;
    assert_eq!(loaded.value(&key(r"C:\c"), &password()), Some(MARKER));
    assert_eq!(store.load_cookies().value, MARKER.as_bytes());
    let tab = &store.load_tabs().value.tabs[0];
    assert_eq!(
        (tab.request.clone(), tab.stamp),
        (secret, Some(Stamp::of(b"x")))
    );
    let entry = &store.load_history().value[0];
    assert!(entry.request().expect("request").url.contains("••••"));
    assert_eq!(
        store.history_body(entry.id).expect("body"),
        MARKER.as_bytes()
    );
}

#[test]
fn unreadable_secrets_are_left_as_they_are_and_not_written_again() {
    let (temporary, store) = store();
    let file = temporary.path().join("http").join("secrets.bin");
    fs::create_dir_all(file.parent().expect("parent")).expect("folder");
    fs::write(&file, "not ours").expect("write");

    let loaded = store.load_secrets();
    assert_eq!(loaded.notice, Some(Notice::SecretsUnreadable));
    assert!(store.save_secrets(&loaded.value).is_err());
    assert_eq!(fs::read(&file).expect("read"), b"not ours");
}

#[test]
fn another_unreadable_file_is_moved_aside() {
    let (temporary, store) = store();
    let folder = temporary.path().join("http");
    fs::create_dir_all(&folder).expect("folder");
    for name in ["tabs.bin", "state.toml", "cookies.bin", "history.jsonl"] {
        fs::write(folder.join(name), "{broken").expect("write");
    }
    assert_eq!(
        store.load_tabs().notice,
        Some(Notice::MovedAside("tabs.bin"))
    );
    assert_eq!(
        store.load_state().notice,
        Some(Notice::MovedAside("state.toml"))
    );
    assert_eq!(
        store.load_cookies().notice,
        Some(Notice::MovedAside("cookies.bin"))
    );
    assert_eq!(
        store.load_history().notice,
        Some(Notice::MovedAside("history.jsonl"))
    );
    for name in ["tabs.bin", "state.toml", "cookies.bin", "history.jsonl"] {
        let kept = fs::read(folder.join(format!("{name}.bad"))).expect("kept");
        assert_eq!(kept, b"{broken", "{name}");
    }
}

#[test]
fn a_failed_local_write_leaves_the_old_file() {
    let (temporary, store) = store();
    store.save_cookies(b"old").expect("save");
    for step in [Step::Create, Step::Write, Step::Sync, Step::Place] {
        assert!(failing(step, 0, || store.save_cookies(b"new content")).is_err());
        assert_eq!(store.load_cookies().value, b"old");
        assert_eq!(listing(&temporary.path().join("http")), ["cookies.bin"]);
    }
}

#[test]
fn history_keeps_the_newest_entries() {
    let (temporary, store) = store();
    let request = request("a");
    for when_ms in 0..5 {
        store
            .add_history(
                &Sent {
                    when_ms,
                    request: &request,
                    api_key: None,
                    status: None,
                    duration_ms: 0,
                    size: 0,
                    body: Some(b"b"),
                },
                3,
            )
            .expect("add");
    }
    let entries = store.load_history().value;
    assert_eq!(
        entries.iter().map(|e| e.when_ms).collect::<Vec<_>>(),
        [2, 3, 4]
    );
    let bodies = temporary.path().join("http").join("history-bodies");
    assert_eq!(listing(&bodies).len(), 3);

    store.clear_history().expect("clear");
    assert!(store.load_history().value.is_empty());
    assert!(listing(&bodies).is_empty());
}

#[test]
fn a_secret_goes_to_a_new_host_only_when_asked() {
    let mut secrets = Secrets::default();
    let mine = key(r"C:\c");
    let global = SecretName::Global("g".to_owned());
    secrets.set(&mine, password(), "v", true, Source::Typed);
    secrets.set(
        &CollectionKey::globals(),
        global.clone(),
        "v",
        true,
        Source::Typed,
    );

    assert_eq!(
        secrets.decide(&mine, &password(), &origin("a")),
        OriginDecision::BindFirst
    );
    secrets.allow(&mine, &password(), &origin("a"));
    assert_eq!(
        secrets.decide(&mine, &password(), &origin("a")),
        OriginDecision::Allowed
    );
    assert_eq!(
        secrets.decide(&mine, &password(), &origin("b")),
        OriginDecision::Ask {
            used_before: vec!["https://a:443".to_owned()]
        }
    );
    assert!(matches!(
        secrets.decide(&CollectionKey::globals(), &global, &origin("a")),
        OriginDecision::Ask { .. }
    ));

    let token = SecretName::Captured {
        environment: "e".to_owned(),
        name: "t".to_owned(),
    };
    secrets.set(
        &mine,
        token.clone(),
        "v",
        true,
        Source::Server(&origin("s")),
    );
    assert_eq!(
        secrets.decide(&mine, &token, &origin("s")),
        OriginDecision::Allowed
    );
    secrets.set(&mine, password(), "imported", true, Source::Other);

    // Same id in another folder, or another id in the same folder: nothing.
    assert_eq!(secrets.value(&key(r"C:\copy"), &password()), None);
    let other = CollectionKey::new("other-id", Path::new(r"C:\c")).expect("key");
    assert_eq!(secrets.value(&other, &password()), None);
    assert!(CollectionKey::new("", Path::new(r"C:\c")).is_none());

    secrets.forget_trust();
    assert!(matches!(
        secrets.decide(&mine, &password(), &origin("a")),
        OriginDecision::Ask { .. }
    ));
}

#[test]
fn a_moved_collection_takes_its_secrets_only_when_the_old_folder_is_gone() {
    let temporary = tempfile::tempdir().expect("folder");
    let old = temporary.path().join("old");
    fs::create_dir(&old).expect("folder");
    let old_key = CollectionKey::new("an-id", &old).expect("key");
    let new_key = key(r"C:\tinytoys-test-new");
    let file = Path::new(r"C:\somewhere\file.txt");
    let mut secrets = Secrets::default();
    secrets.set(&old_key, password(), "v", true, Source::Typed);
    secrets.allow(&old_key, &password(), &origin("a"));
    secrets.allow_file(&old_key, file);
    assert!(secrets.allows_file(&old_key, Path::new(r"\\?\C:\somewhere\file.txt")));

    assert_eq!(secrets.moved_from(&new_key), None);
    assert!(!secrets.adopt(old_key.root(), &new_key, false));
    fs::remove_dir(&old).expect("remove");
    assert_eq!(
        secrets.moved_from(&new_key).as_deref(),
        Some(old_key.root())
    );
    assert!(secrets.adopt(old_key.root(), &new_key, true));
    assert_eq!(
        secrets.decide(&new_key, &password(), &origin("a")),
        OriginDecision::Allowed
    );
    assert!(matches!(
        secrets.decide(&new_key, &password(), &origin("b")),
        OriginDecision::Ask { .. }
    ));
    assert!(!secrets.allows_file(&new_key, file));
}

#[test]
fn renames_move_secrets_and_local_settings_and_deletes_drop_settings() {
    let mine = key(r"C:\c");
    let mut secrets = Secrets::default();
    let in_folder = |folder: &str| SecretName::FolderVariable {
        folder: folder.to_owned(),
        name: "n".to_owned(),
    };
    let in_environment = |environment: &str| SecretName::EnvironmentVariable {
        environment: environment.to_owned(),
        name: "n".to_owned(),
    };
    secrets.set(&mine, in_folder("a/b"), "f", true, Source::Typed);
    secrets.set(&mine, in_environment("local"), "e", true, Source::Typed);
    secrets.moved(&mine, &rel("a"), &rel("z"));
    secrets.moved(
        &mine,
        &rel("environments/local.toml"),
        &rel("environments/dev.toml"),
    );
    assert_eq!(secrets.value(&mine, &in_folder("z/b")), Some("f"));
    assert_eq!(secrets.value(&mine, &in_environment("dev")), Some("e"));

    let (_temporary, store) = store();
    let mut state = State::default();
    let off = RequestLocal {
        certificate_off: ["https://a:443".to_owned()].into(),
        ..RequestLocal::default()
    };
    state
        .set_request_local(&mine, &rel("a/r.toml"), off.clone())
        .expect("set");
    state.moved(&mine, &rel("a"), &rel("z"));
    store.save_state(&state).expect("save");
    let mut state = store.load_state().value;
    assert_eq!(state.request_local(&mine, &rel("z/r.toml")), Some(&off));
    assert_eq!(
        state.request_local(&key(r"C:\copy"), &rel("z/r.toml")),
        None
    );
    state.removed(&mine, &rel("z"));
    assert_eq!(state.request_local(&mine, &rel("z/r.toml")), None);
}

#[test]
fn only_a_captured_value_can_be_free_and_what_is_allowed_for_one_is_kept_on_disk() {
    let (_folder, store) = store();
    let mine = key("mine");
    let mut secrets = Secrets::default();
    let captured = SecretName::Captured {
        environment: "local".to_owned(),
        name: "t".to_owned(),
    };
    for name in [&captured, &password()] {
        secrets.set(&mine, name.clone(), "v", true, Source::Typed);
        secrets.note_capture(&mine, name, "status", true);
    }
    assert!(secrets.goes_anywhere(&mine, &captured));
    assert!(!secrets.goes_anywhere(&mine, &password()));
    // the origin no request can have gives nothing away any more
    let mut star = origin("*");
    star.port = 0;
    secrets.allow(&mine, &password(), &star);
    assert_ne!(
        secrets.decide(&mine, &password(), &origin("a")),
        OriginDecision::Allowed
    );
    secrets.set(&mine, captured.clone(), "w", true, Source::Typed);
    assert!(!secrets.goes_anywhere(&mine, &captured), "another value");

    secrets.allow_captured(&mine, &captured, "https://s:443", "https://a:443");
    store.save_secrets(&secrets).expect("saved");
    let mut kept = store.load_secrets().value;
    let hosts = |secrets: &Secrets| {
        secrets
            .captured_hosts(&mine, &captured, "https://s:443")
            .len()
    };
    assert_eq!(hosts(&kept), 1);
    assert!(
        kept.captured_hosts(&mine, &captured, "https://x:443")
            .is_empty()
    );
    kept.forget_trust();
    assert_eq!(hosts(&kept), 0);
}
