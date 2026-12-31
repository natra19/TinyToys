//! One test per finding of the independent review of the store.

use std::os::windows::fs::OpenOptionsExt;

use super::*;
use crate::assemble::Origin;
use crate::store::local::{
    LocalData, LocalProxy, LocalStore, OriginDecision, Protector, RequestLocal, SecretName,
    Secrets, Sent, Source, State,
};
use crate::store::trust::CollectionKey;

struct Plain;

impl Protector for Plain {
    fn protect(&self, plain: &[u8]) -> io::Result<Vec<u8>> {
        Ok(plain.to_vec())
    }

    fn unprotect(&self, protected: &[u8]) -> io::Result<Vec<u8>> {
        Ok(protected.to_vec())
    }
}

fn origin(host: &str) -> Origin {
    Origin {
        https: true,
        host: host.to_owned(),
        port: 443,
    }
}

#[test]
fn a_new_captured_value_keeps_no_earlier_host() {
    let key = CollectionKey::new("id", Path::new(r"C:\c")).expect("key");
    let token = SecretName::Captured {
        environment: "e".to_owned(),
        name: "t".to_owned(),
    };
    let mut secrets = Secrets::default();
    let (evil, real) = (origin("evil"), origin("real"));
    secrets.set(&key, token.clone(), "junk", true, Source::Server(&evil));
    secrets.allow(&key, &token, &origin("allowed"));
    secrets.set(
        &key,
        token.clone(),
        "real-token",
        true,
        Source::Server(&real),
    );
    for host in ["evil", "allowed"] {
        let decision = secrets.decide(&key, &token, &origin(host));
        assert!(matches!(decision, OriginDecision::Ask { .. }), "{host}");
    }
    assert_eq!(secrets.decide(&key, &token, &real), OriginDecision::Allowed);

    // The same server renews its token: what the user allowed for it stays.
    secrets.allow(&key, &token, &origin("api"));
    let renewed = Source::Server(&real);
    secrets.set(&key, token.clone(), "renewed", true, renewed);
    let decision = secrets.decide(&key, &token, &origin("api"));
    assert_eq!(decision, OriginDecision::Allowed);
    // An allowed host is not the source: its own value starts anew.
    let other = Source::Server(&origin("api"));
    secrets.set(&key, token.clone(), "from-api", true, other);
    assert!(matches!(
        secrets.decide(&key, &token, &real),
        OriginDecision::Ask { .. }
    ));

    // Typed over captured: as new as any typed value.
    secrets.set(&key, token.clone(), "typed", true, Source::Typed);
    assert_eq!(
        secrets.decide(&key, &token, &real),
        OriginDecision::BindFirst
    );
    // Captured over typed and sent.
    secrets.allow(&key, &token, &real);
    secrets.set(&key, token.clone(), "captured", true, Source::Server(&evil));
    assert!(matches!(
        secrets.decide(&key, &token, &real),
        OriginDecision::Ask { .. }
    ));
    // Imported over captured.
    secrets.set(&key, token.clone(), "imported", true, Source::Other);
    assert!(matches!(
        secrets.decide(&key, &token, &evil),
        OriginDecision::Ask { .. }
    ));
}

/// Pairs that `to_lowercase` calls one name and NTFS keeps apart.
#[test]
fn a_rename_never_replaces_a_file_whose_name_only_folds_the_same() {
    for (other, own) in [
        ("k", "\u{212A}"),
        ("\u{3c9}", "\u{2126}"),
        ("\u{e5}", "\u{212B}"),
    ] {
        let (_temporary, dir) = collection();
        put(
            &dir,
            &format!("{other}.toml"),
            "format = 1\nname = \"keep\"\n",
        );
        put(&dir, &format!("{own}.toml"), "format = 1\nname = \"own\"\n");

        dir.rename(&rel(&format!("{own}.toml")), other, &mut Nothing)
            .expect("rename");

        assert!(
            text(&dir, &format!("{other}.toml")).contains("keep"),
            "{other}"
        );
        assert_eq!(listing(dir.root()).len(), 3, "{other}");
    }
}

#[test]
fn a_change_of_case_of_the_own_name_works() {
    let (_temporary, dir) = collection();
    put(&dir, "One.toml", "format = 1\nname = \"One\"\n");
    fs::create_dir(dir.root().join("Books")).expect("folder");
    dir.rename(&rel("One.toml"), "one", &mut Nothing)
        .expect("file");
    dir.rename(&rel("Books"), "books", &mut Nothing)
        .expect("folder");
    let found = listing(dir.root());
    assert!(found.contains(&"one.toml".to_owned()) && found.contains(&"books".to_owned()));
    assert!(!found.contains(&"One.toml".to_owned()));
}

#[test]
fn a_locked_history_list_never_costs_a_body() {
    let temporary = tempfile::tempdir().expect("folder");
    let folder = temporary.path().join("http");
    let store = LocalStore::new(folder.clone(), Plain);
    let request = request("a");
    let sent = |body| Sent {
        when_ms: 0,
        request: &request,
        api_key: None,
        status: None,
        duration_ms: 0,
        size: 0,
        body: Some(body),
    };
    store.add_history(&sent(b"first"), 10).expect("add");
    let lock = fs::File::options()
        .read(true)
        .share_mode(0)
        .open(folder.join("history.jsonl"))
        .expect("lock");
    assert!(store.add_history(&sent(b"second"), 10).is_err());
    drop(lock);
    assert_eq!(store.history_body(1).expect("body"), b"first");

    // A damaged line may have been the one of the highest id.
    fs::write(folder.join("history.jsonl"), "{damaged\n").expect("damage");
    let store = LocalStore::new(folder, Plain);
    store.add_history(&sent(b"third"), 10).expect("add");
    assert_eq!(store.history_body(1).expect("body"), b"first");
}

#[test]
fn an_invalid_file_is_not_touched_by_the_order() {
    let (_temporary, dir) = collection();
    let invalid = "format = 1\norder = [\"b.toml\"]\n[auth]\ntype = \"zzz\"\n";
    put(&dir, "collection.toml", invalid);
    put(&dir, "a.toml", "format = 1\n");
    put(&dir, "b.toml", "format = 1\n");
    assert!(dir.reorder(&RelPath::root(), &["a.toml".into()]).is_err());
    assert_eq!(text(&dir, "collection.toml"), invalid);
}

#[test]
fn nothing_at_the_root_is_named_environments() {
    let (_temporary, dir) = collection();
    put(&dir, "sub/environments/r.toml", "format = 1\n");
    dir.move_to(
        &rel("sub/environments"),
        &RelPath::root(),
        None,
        &mut Nothing,
    )
    .expect("move");
    assert!(dir.root().join("environments-1").join("r.toml").exists());
}

#[test]
fn a_second_broken_file_does_not_replace_the_first() {
    let temporary = tempfile::tempdir().expect("folder");
    let folder = temporary.path().join("http");
    fs::create_dir_all(&folder).expect("folder");
    let store = LocalStore::new(folder.clone(), Plain);
    for content in ["{first", "{second"] {
        fs::write(folder.join("tabs.bin"), content).expect("write");
        store.load_tabs();
    }
    assert_eq!(
        fs::read(folder.join("tabs.bin.bad")).expect("first"),
        b"{first"
    );
    assert_eq!(
        fs::read(folder.join("tabs.bin.bad-2")).expect("second"),
        b"{second"
    );
}

#[test]
fn debug_shows_no_content() {
    let (_temporary, dir) = collection();
    put(
        &dir,
        "a.toml",
        "format = 1\nurl = 'https://u:marker-9f@x'\nheaders = [{ name = 'Cookie', value = 'marker-9f' }]\n",
    );
    let tree = dir.load();
    assert!(!format!("{tree:?}").contains("marker-9f"));
    let loaded = dir.read::<Request>(&rel("a.toml")).expect("read");
    assert!(!format!("{loaded:?} {:?}", loaded.model).contains("marker-9f"));

    let temporary = tempfile::tempdir().expect("folder");
    let store = LocalStore::new(temporary.path().join("http"), Plain);
    store.save_cookies(b"marker-9f").expect("save");
    let cookies = format!("{:?}", store.load_cookies());
    assert!(!cookies.contains("109, 97, 114"), "{cookies}");
}

#[test]
fn a_password_in_a_url_is_masked_whatever_it_holds() {
    for url in [
        "http://u:pa?ss@host/x",
        "http://u:pa#ss@host/x",
        "u:12?3@host",
        "https://u:pa?s=s@host",
    ] {
        let mut request = request("a");
        request.url = url.to_owned();
        let kept = crate::mask::for_history(&request, None).url;
        assert!(
            !kept.contains("pa") && !kept.contains("12"),
            "{url} -> {kept}"
        );
        assert!(kept.contains("host"), "{url} -> {kept}");
    }
    for url in ["http://host:8080?mail=a@b", "http://host?mail=a@b"] {
        let mut request = request("a");
        request.url = url.to_owned();
        assert_eq!(crate::mask::for_history(&request, None).url, url);
    }
}

fn environment_secret(environment: &str) -> SecretName {
    SecretName::EnvironmentVariable {
        environment: environment.to_owned(),
        name: "pw".to_owned(),
    }
}

fn environment(name: &str) -> crate::model::Environment {
    crate::model::Environment {
        format: 1,
        name: name.to_owned(),
        variables: Vec::new(),
    }
}

#[test]
fn what_a_deleted_item_left_is_dropped_when_its_path_is_used_again() {
    let (temporary, dir) = collection();
    let store = LocalStore::new(temporary.path().join("http"), Plain);
    let key = CollectionKey::new("id", dir.root()).expect("key");
    let (mut secrets, mut state) = (Secrets::default(), State::default());
    let in_folder = |folder: &str| SecretName::FolderVariable {
        folder: folder.to_owned(),
        name: "pw".to_owned(),
    };
    for name in [
        environment_secret("prod"),
        in_folder("shelf"),
        in_folder("shelf/a"),
    ] {
        secrets.set(&key, name, "old", true, Source::Typed);
    }
    let off = RequestLocal {
        certificate_off: ["https://a:443".to_owned()].into(),
        ..RequestLocal::default()
    };
    state
        .set_request_local(&key, &rel("one.toml"), off.clone())
        .expect("set");
    let mut data = LocalData {
        store: &store,
        key: Some(&key),
        secrets: &mut secrets,
        state: &mut state,
    };
    let prod = dir
        .create_environment(&environment("staging"), &mut data)
        .expect("staging");
    // Deleting keeps everything, for a restore from the Recycle Bin.
    assert_eq!(
        data.secrets.value(&key, &environment_secret("prod")),
        Some("old")
    );

    data.secrets.set(
        &key,
        environment_secret("staging"),
        "new",
        true,
        Source::Typed,
    );
    dir.rename(&prod.path, "prod", &mut data).expect("rename");
    assert_eq!(
        data.secrets.value(&key, &environment_secret("prod")),
        Some("new")
    );

    let books = dir
        .create_folder(&RelPath::root(), &folder("Books"), &mut data)
        .expect("books");
    dir.rename(&books.path, "Shelf", &mut data).expect("rename");
    assert_eq!(data.secrets.value(&key, &in_folder("shelf")), None);
    assert_eq!(data.secrets.value(&key, &in_folder("shelf/a")), None);

    dir.create_request(&RelPath::root(), &request("One"), &mut data)
        .expect("one");
    assert_eq!(state.request_local(&key, &rel("one.toml")), None);
    let written = store.load_secrets().value;
    assert_eq!(written.value(&key, &in_folder("shelf")), None);
    assert_eq!(
        store
            .load_state()
            .value
            .request_local(&key, &rel("one.toml")),
        None
    );
}

#[test]
fn a_path_whose_leftovers_cannot_be_dropped_is_not_used() {
    let (temporary, dir) = collection();
    let folder = temporary.path().join("http");
    let store = LocalStore::new(folder.clone(), Plain);
    let key = CollectionKey::new("id", dir.root()).expect("key");
    let (mut secrets, mut state) = (Secrets::default(), State::default());
    secrets.set(&key, environment_secret("prod"), "old", true, Source::Typed);
    store.save_secrets(&secrets).expect("save");
    let mut data = LocalData {
        store: &store,
        key: Some(&key),
        secrets: &mut secrets,
        state: &mut state,
    };
    let made = failing(Step::Place, 0, || {
        dir.create_environment(&environment("prod"), &mut data)
    });
    assert!(matches!(made, Err(StoreError::LocalData(_))));
    assert!(!dir.root().join("environments").join("prod.toml").exists());
    // Still there, so the retry drops and writes it.
    dir.create_environment(&environment("prod"), &mut data)
        .expect("retry");
    assert_eq!(
        store
            .load_secrets()
            .value
            .value(&key, &environment_secret("prod")),
        None
    );
}

#[test]
fn only_a_plain_proxy_address_is_stored() {
    let key = CollectionKey::new("id", Path::new(r"C:\c")).expect("key");
    let mut state = State::default();
    for (address, taken) in [
        ("proxy:8080", true),
        ("HTTP://[::1]:80", true),
        ("user:pw@proxy:8080", false),
        ("http://user:pw@proxy:8080", false),
        ("https://proxy:8080", false),
        ("proxy", false),
        ("a:1;b:2", false),
    ] {
        let local = RequestLocal {
            proxy: Some(LocalProxy::Manual(address.to_owned())),
            ..RequestLocal::default()
        };
        let set = state.set_request_local(&key, &rel("r.toml"), local);
        assert_eq!(set.is_ok(), taken, "{address}");
    }
    let temporary = tempfile::tempdir().expect("folder");
    let store = LocalStore::new(temporary.path().join("http"), Plain);
    for proxy in [LocalProxy::None, LocalProxy::Manual("p:1".to_owned())] {
        let local = RequestLocal {
            proxy: Some(proxy),
            ..RequestLocal::default()
        };
        state
            .set_request_local(&key, &rel("r.toml"), local.clone())
            .expect("set");
        store.save_state(&state).expect("save");
        assert!(store.load_state().value.request_local(&key, &rel("r.toml")) == Some(&local));
    }
}
