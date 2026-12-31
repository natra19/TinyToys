//! Each format from a file on disk to the tree and back through export, hostile files, name
//! clashes, cancel at each step and disk errors. Everything is in temporary folders.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use tt_http::import::Bundle;
use tt_http::store::local::{LocalStore, SecretName, Secrets, State};
use tt_http::store::trust::CollectionKey;
use tt_http::store::{CollectionDir, Node, Tree};

use super::Stop;
use super::export::{self, Done, Format};
use super::source::{self, Detected, Kind};
use super::write::{self, Vault, Written};
use crate::adapters::Dpapi;
use crate::trust::local::Shared;
use crate::window::desktop::SaveTo;

mod beside;
mod names;
mod safety;

pub(crate) const MARKER: &str = "TT-SECRET-7f3a";

pub(crate) const POSTMAN: &str = r#"{
  "info": {"name": "Book shop", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
  "auth": {"type": "bearer", "bearer": [{"key": "token", "value": "TT-SECRET-7f3a-auth"}]},
  "variable": [
    {"key": "base", "value": "https://api.example.test"},
    {"key": "api_token", "value": "TT-SECRET-7f3a-var"}
  ],
  "item": [
    {"name": "Books", "variable": [{"key": "password", "value": "TT-SECRET-7f3a-folder"}], "item": [
      {"name": "Zeta first", "request": {"method": "GET", "url": "{{base}}/books"}},
      {"name": "Add", "event": [{"listen": "test", "script": {"exec": ["pm.test()"]}}],
       "request": {"method": "POST", "url": "{{base}}/books",
         "header": [{"key": "Authorization", "value": "Bearer TT-SECRET-7f3a-header"}],
         "body": {"mode": "raw", "raw": "{\"a\":1}", "options": {"raw": {"language": "json"}}}}}
    ]},
    {"name": "Health", "request": {"method": "GET", "url": "{{base}}/health"}}
  ]
}"#;

pub(crate) fn file(folder: &Path, name: &str, text: &str) -> PathBuf {
    let path = folder.join(name);
    fs::write(&path, text).expect("a test file");
    path
}

struct Bench {
    folder: tempfile::TempDir,
    vault: Vault,
}

impl Bench {
    fn new() -> Self {
        let folder = tempfile::tempdir().expect("folder");
        let vault = Vault {
            store: Arc::new(LocalStore::new(folder.path().join("data"), Dpapi)),
            shared: Shared::default(),
        };
        Self { folder, vault }
    }

    fn path(&self) -> &Path {
        self.folder.path()
    }

    fn parent(&self) -> PathBuf {
        self.path().join("out")
    }

    fn read(&self, kind: Kind, path: &Path) -> Result<Bundle, Stop> {
        source::read(kind, path, [3; 16], &AtomicBool::new(false))
    }

    fn make(
        &self,
        bundle: &Bundle,
        step: &mut dyn FnMut() -> Result<(), Stop>,
    ) -> Result<Written, Stop> {
        write::new_collection(
            &self.parent(),
            bundle,
            [9; 16],
            tt_win::atomic_file::move_new,
            &self.vault,
            step,
        )
    }

    fn imported(&self, kind: Kind, path: &Path) -> (Written, Tree, Bundle) {
        let bundle = self.read(kind, path).expect("reads");
        let written = self.make(&bundle, &mut || Ok(())).expect("makes");
        let dir = open(&written.root);
        (written, dir.load(), bundle)
    }

    fn secrets(&self) -> Secrets {
        self.vault.shared.lock().secrets.clone()
    }

    fn key(&self, root: &Path) -> CollectionKey {
        let tree = open(root).load();
        let id = tree.file.expect("collection").model.id;
        CollectionKey::new(&id, open(root).root()).expect("an id")
    }

    fn export(&self, root: &Path, format: Format, secrets: bool) -> tt_http::export::Export {
        export::preview(
            &open(root),
            &self.secrets(),
            &State::default(),
            format,
            secrets,
            &|| false,
        )
        .expect("exports")
    }
}

fn open(root: &Path) -> CollectionDir {
    CollectionDir::open(root, tt_win::atomic_file::move_new).expect("a collection")
}

fn names(nodes: &[Node]) -> Vec<String> {
    let mut out = Vec::new();
    for node in nodes {
        match node {
            Node::Request(request) => out.push(request.name.clone()),
            Node::Folder(folder) => {
                out.push(format!("{}/", folder.name));
                out.extend(names(&folder.children));
            }
        }
    }
    out
}

/// Every byte of every file below `folder`.
pub(crate) fn everything(folder: &Path) -> Vec<u8> {
    let mut out = Vec::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(everything(&path));
        } else {
            out.extend(fs::read(&path).expect("reads"));
        }
    }
    out
}

pub(crate) fn holds(bytes: &[u8], text: &str) -> bool {
    bytes.windows(text.len()).any(|at| at == text.as_bytes())
}

/// The log of this thread while `work` runs.
fn logged(work: impl FnOnce()) -> String {
    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);
    impl Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("log").extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let buffer = Buffer::default();
    let writer = buffer.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::with_default(subscriber, work);
    let bytes = buffer.0.lock().expect("log").clone();
    String::from_utf8_lossy(&bytes).into_owned()
}

#[test]
fn a_postman_file_becomes_a_tree_with_its_secrets_outside_the_files() {
    let bench = Bench::new();
    let path = file(bench.path(), "shop.json", POSTMAN);
    let log = logged(|| {
        let (written, tree, _) = bench.imported(Kind::Postman, &path);
        assert_eq!(written.name, "Book shop");
        assert_eq!((written.counts.requests, written.counts.folders), (3, 1));
        // the order of the file, not of the names
        assert_eq!(
            names(&tree.children),
            ["Books/", "Zeta first", "Add", "Health"]
        );
        assert!(!holds(&everything(&written.root), MARKER));
        let key = bench.key(&written.root);
        let secrets = bench.secrets();
        let variable = SecretName::CollectionVariable("api_token".to_owned());
        assert_eq!(secrets.value(&key, &variable), Some("TT-SECRET-7f3a-var"));
        let folder = SecretName::FolderVariable {
            folder: "books".to_owned(),
            name: "password".to_owned(),
        };
        assert_eq!(secrets.value(&key, &folder), Some("TT-SECRET-7f3a-folder"));
        // `secrets.bin` is encrypted
        assert!(!holds(&everything(&bench.path().join("data")), MARKER));
        assert!(bench.path().join("data/secrets.bin").is_file());

        let without = bench.export(&written.root, Format::Postman, false);
        assert!(!without.has_secret);
        assert!(without.files.iter().all(|f| !holds(&f.bytes, MARKER)));
        assert!(!without.left_out.is_empty());
        let with = bench.export(&written.root, Format::Postman, true);
        assert!(with.has_secret);
        for value in ["-auth", "-var", "-folder"] {
            let value = format!("{MARKER}{value}");
            assert!(
                with.files.iter().any(|f| holds(&f.bytes, &value)),
                "{value}"
            );
        }
        // and what was written reads again
        let again = file(bench.path(), "again.json", "");
        fs::write(&again, &with.files[0].bytes).expect("writes");
        let bundle = bench.read(Kind::Postman, &again).expect("reads");
        assert_eq!(bundle.requests().len(), 3);
    });
    assert!(!log.contains(MARKER), "a secret is in the log");
}

#[test]
fn every_other_format_comes_in_and_goes_out() {
    let sources: [(Kind, &str, String); 4] = [
        (
            Kind::Http,
            "api.http",
            "### List\nGET https://a.test/list\n\n### Add\nPOST https://a.test/add\nContent-Type: \
             application/json\n\n{\"a\":1}\n"
                .to_owned(),
        ),
        (
            Kind::OpenApi,
            "api.yaml",
            "openapi: 3.0.0\ninfo: {title: T, version: '1'}\nservers: [{url: 'https://a.test'}]\n\
             paths:\n  /list:\n    get: {summary: List, responses: {}}\n  /add:\n    post: \
             {summary: Add, responses: {}}\n"
                .to_owned(),
        ),
        (
            Kind::Har,
            "api.har",
            format!(
                r#"{{"log":{{"entries":[
                {{"request":{{"method":"GET","url":"https://a.test/list","headers":[{{"name":"Cookie","value":"{MARKER}"}}]}}}},
                {{"request":{{"method":"POST","url":"https://a.test/add","headers":[]}}}}]}}}}"#
            ),
        ),
        (Kind::Bruno, "", String::new()),
    ];
    for (kind, name, text) in sources {
        let bench = Bench::new();
        let path = if kind == Kind::Bruno {
            let folder = bench.path().join("bruno");
            fs::create_dir_all(folder.join("sub")).expect("folder");
            fs::create_dir_all(folder.join("node_modules")).expect("folder");
            file(
                &folder,
                "bruno.json",
                r#"{"version":"1","name":"B","type":"collection"}"#,
            );
            for (at, verb) in [("list.bru", "get"), ("sub/add.bru", "post")] {
                let text = format!(
                    "meta {{\n  name: {at}\n  type: http\n}}\n\n{verb} {{\n  url: \
                     https://a.test/x\n}}\n"
                );
                file(&folder, at, &text);
            }
            file(&folder.join("node_modules"), "no.bru", "not read");
            folder
        } else {
            file(bench.path(), name, &text)
        };
        let detected = source::detect(&path);
        if kind != Kind::Bruno {
            assert_eq!(detected.kind, Some(kind), "{name}");
            assert!(!detected.environments_only);
        }
        let (written, _, _) = bench.imported(kind, &path);
        assert_eq!(written.counts.requests, 2, "{kind:?}");
        assert!(!holds(&everything(&written.root), MARKER));
        for format in [Format::Postman, Format::Http] {
            let exported = bench.export(&written.root, format, false);
            assert!(holds(&exported.files[0].bytes, "a.test"), "{kind:?}");
        }
    }
}

#[test]
fn environments_go_into_an_open_collection_without_replacing_one() {
    let bench = Bench::new();
    let shop = file(bench.path(), "shop.json", POSTMAN);
    let (written, _, _) = bench.imported(Kind::Postman, &shop);
    let env = file(
        bench.path(),
        "http-client.private.env.json",
        &format!(r#"{{"local": {{"key": "{MARKER}-env"}}}}"#),
    );
    assert_eq!(
        source::detect(&env),
        Detected {
            kind: Some(Kind::Http),
            environments_only: true
        }
    );
    let bundle = bench.read(Kind::Http, &env).expect("reads");
    let dir = open(&written.root);
    let key = bench.key(&written.root);
    let add = |step: &mut dyn FnMut() -> Result<(), Stop>| {
        write::into_collection(&dir, Some(&key), "Book shop", &bundle, &bench.vault, step)
    };
    // a cancel before the secrets takes the new file and folder away again
    let mut passed = 0;
    let cancelled = add(&mut || {
        passed += 1;
        if passed > 2 {
            Err(Stop::Cancelled)
        } else {
            Ok(())
        }
    });
    assert_eq!(cancelled.err(), Some(Stop::Cancelled));
    assert!(!written.root.join("environments").exists());

    let first = add(&mut || Ok(())).expect("adds");
    assert_eq!(first.counts.environments, 1);
    assert!(first.notes.is_empty());
    let kept = fs::read(written.root.join("environments/local.toml")).expect("reads");
    let second = add(&mut || Ok(())).expect("adds");
    assert!(
        second.notes[0].ends_with("is local-2."),
        "{:?}",
        second.notes
    );
    assert_eq!(
        fs::read(written.root.join("environments/local.toml")).expect("reads"),
        kept
    );
    assert!(!holds(&everything(&written.root), MARKER));
    let name = SecretName::EnvironmentVariable {
        environment: "local-2".to_owned(),
        name: "key".to_owned(),
    };
    let value = format!("{MARKER}-env");
    assert_eq!(bench.secrets().value(&key, &name), Some(value.as_str()));
}

/// The place a save dialog would give.
pub(crate) struct At(pub(crate) PathBuf);

impl SaveTo for At {
    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, bytes: &[u8]) -> std::io::Result<()> {
        tt_win::atomic_file::write(&self.0, bytes, tt_win::atomic_file::Existing::Replace)
    }
}

#[test]
fn files_beside_the_chosen_one_are_replaced_only_when_named() {
    let bench = Bench::new();
    let env = file(
        bench.path(),
        "shop.json",
        &POSTMAN.replace("Book shop", "Shop"),
    );
    let (written, _, _) = bench.imported(Kind::Postman, &env);
    fs::create_dir_all(written.root.join("environments")).expect("folder");
    file(
        &written.root.join("environments"),
        "local.toml",
        "format = 1\nname = \"local\"\n",
    );
    let exported = bench.export(&written.root, Format::Postman, false);
    let beside = &exported.files[1].name;
    let out = bench.path().join("export");
    fs::create_dir_all(&out).expect("folder");
    let target = At(out.join("chosen.json"));
    fs::write(out.join(beside), "mine").expect("writes");
    let asked = export::write(&target, &exported.files, &[]);
    assert_eq!(asked, Ok(Done::Ask(vec![beside.clone()])));
    assert!(!target.0.exists(), "nothing is written before the answer");
    assert_eq!(fs::read_to_string(out.join(beside)).expect("reads"), "mine");
    let done = export::write(&target, &exported.files, std::slice::from_ref(beside));
    assert_eq!(done, Ok(Done::Written(2)));
    assert_ne!(fs::read_to_string(out.join(beside)).expect("reads"), "mine");

    // a failure leaves what was there
    let blocked = At(out.join("folder.json"));
    fs::create_dir_all(&blocked.0).expect("folder");
    let failed = export::write(&blocked, &exported.files[..1], &[]);
    assert!(failed.is_err_and(|r| r.message.starts_with("Couldn't save") && !r.changed));
    // a file beside must not be the chosen one
    let clash = At(out.join(beside));
    assert!(export::write(&clash, &exported.files, &[]).is_err());
}
