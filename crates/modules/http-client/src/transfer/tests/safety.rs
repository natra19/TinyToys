//! Hostile files, links, taken names, cancel and disk errors: nothing half made.

use super::*;

#[test]
fn hostile_and_wrong_files_make_nothing() {
    let bench = Bench::new();
    let deep = "[".repeat(100_000);
    let cases: [(Kind, &str, &[u8]); 7] = [
        (Kind::Postman, "deep.json", deep.as_bytes()),
        (Kind::Postman, "binary.json", &[0, 159, 146, 150]),
        (Kind::OpenApi, "swagger.yaml", b"swagger: '2.0'\n"),
        (Kind::Http, "empty.http", b"# nothing\n"),
        (Kind::Har, "cut.har", br#"{"log":{"entries":[{"#),
        (Kind::Http, "cut.env.json", b"{"),
        (Kind::Bruno, "not-a-folder.bru", b"x"),
    ];
    for (kind, name, bytes) in cases {
        let path = bench.path().join(name);
        fs::write(&path, bytes).expect("writes");
        let Err(Stop::Failed(reason)) = bench.read(kind, &path) else {
            panic!("{name} was taken");
        };
        assert!(reason.starts_with("Couldn't import: "), "{reason}");
        assert!(reason.ends_with("Nothing was created."), "{reason}");
    }
    let large = bench.path().join("large.json");
    let out = fs::File::create(&large).expect("file");
    out.set_len(17 * 1024 * 1024).expect("size");
    let Err(Stop::Failed(reason)) = bench.read(Kind::Postman, &large) else {
        panic!("a large file was taken");
    };
    assert!(reason.contains("larger than 16 MB"), "{reason}");
    let gone = bench.read(Kind::Har, &bench.path().join("gone.har"));
    assert!(matches!(gone, Err(Stop::Failed(r)) if r.contains("not there")));
    assert!(!bench.parent().exists());
}

#[test]
fn links_are_not_followed() {
    let bench = Bench::new();
    let outside = bench.path().join("outside");
    fs::create_dir_all(&outside).expect("folder");
    let text = "meta {\n  name: out\n  type: http\n}\n\nget {\n  url: https://out.test\n}\n";
    file(&outside, "out.bru", text);
    let folder = bench.path().join("bruno");
    fs::create_dir_all(&folder).expect("folder");
    file(&folder, "in.bru", &text.replace("out", "in"));
    let manifest = r#"{"version":"1","name":"B","type":"collection"}"#;
    file(&folder, "bruno.json", manifest);
    // a junction needs no privilege
    let made = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(folder.join("linked"))
        .arg(&outside)
        .output()
        .expect("mklink runs");
    assert!(made.status.success(), "no junction");
    let bundle = bench.read(Kind::Bruno, &folder).expect("reads");
    assert_eq!(bundle.requests().len(), 1);
    assert!(
        bundle
            .report
            .left_out
            .iter()
            .any(|e| e.what.contains("links"))
    );
    // the chosen folder itself must not be a link
    let linked = bench.read(Kind::Bruno, &folder.join("linked"));
    assert!(matches!(linked, Err(Stop::Failed(_))));
}

#[test]
fn a_name_that_is_taken_is_left_alone() {
    let bench = Bench::new();
    let taken = bench.parent().join("book-shop");
    fs::create_dir_all(&taken).expect("folder");
    file(&taken, "collection.toml", "mine");
    let path = file(bench.path(), "shop.json", POSTMAN);
    let (written, _, _) = bench.imported(Kind::Postman, &path);
    assert!(written.root.ends_with("book-shop-2"), "{:?}", written.root);
    assert!(
        written.notes[0].contains("book-shop-2"),
        "{:?}",
        written.notes
    );
    assert_eq!(
        fs::read_to_string(taken.join("collection.toml")).expect("reads"),
        "mine"
    );
}

#[test]
fn a_cancel_at_any_step_leaves_nothing() {
    let bench = Bench::new();
    let path = file(bench.path(), "shop.json", POSTMAN);
    let bundle = bench.read(Kind::Postman, &path).expect("reads");
    let mut steps = 0;
    for stop_at in 0..100 {
        let mut passed = 0;
        let made = bench.make(&bundle, &mut || {
            if passed == stop_at {
                return Err(Stop::Cancelled);
            }
            passed += 1;
            Ok(())
        });
        if made.is_ok() {
            steps = stop_at;
            break;
        }
        assert_eq!(made.err(), Some(Stop::Cancelled));
        assert!(
            !bench.parent().exists(),
            "something was left at step {stop_at}"
        );
        assert!(!bench.path().join("data/secrets.bin").exists());
    }
    assert!(steps >= 8, "only {steps} steps were tried");
    let flag = AtomicBool::new(true);
    let read = source::read(Kind::Postman, &path, [0; 16], &flag);
    assert_eq!(read.err(), Some(Stop::Cancelled));
}

#[test]
fn a_disk_error_leaves_nothing_and_touches_nothing_that_was_there() {
    let bench = Bench::new();
    let path = file(bench.path(), "shop.json", POSTMAN);
    let bundle = bench.read(Kind::Postman, &path).expect("reads");
    // the place to save in is a file
    fs::write(bench.parent(), "a file").expect("writes");
    let made = bench.make(&bundle, &mut || Ok(()));
    assert!(matches!(made, Err(Stop::Failed(r)) if r.ends_with("Nothing was created.")));
    fs::remove_file(bench.parent()).expect("removes");
    // the secret store can't be written
    fs::create_dir_all(bench.path().join("data/secrets.bin")).expect("folder");
    fs::create_dir_all(bench.parent()).expect("folder");
    let made = bench.make(&bundle, &mut || Ok(()));
    assert!(
        matches!(&made, Err(Stop::Failed(r)) if r.contains("secrets")),
        "{made:?}"
    );
    assert_eq!(fs::read_dir(bench.parent()).expect("there").count(), 0);
}
