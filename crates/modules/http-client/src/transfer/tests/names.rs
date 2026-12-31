//! Environment names that are taken, and the most a collection holds.

use std::fs;

use super::*;

fn environments(bench: &Bench, root: &Path, text: &str) -> Written {
    let env = file(bench.path(), "http-client.env.json", text);
    let bundle = bench.read(Kind::Http, &env).expect("reads");
    write::into_collection(
        &open(root),
        Some(&bench.key(root)),
        "Book shop",
        &bundle,
        &bench.vault,
        &mut || Ok(()),
    )
    .expect("adds")
}

fn shop(bench: &Bench) -> Written {
    let path = file(bench.path(), "shop.json", POSTMAN);
    bench.imported(Kind::Postman, &path).0
}

#[test]
fn a_name_in_any_case_or_under_another_file_name_is_not_used_twice() {
    let bench = Bench::new();
    let written = shop(&bench);
    let folder = written.root.join("environments");
    fs::create_dir_all(&folder).expect("folder");
    file(&folder, "stg.toml", "format = 1\nname = \"Staging\"\n");

    let added = environments(&bench, &written.root, r#"{"staging": {"a": "1"}}"#);
    assert_eq!(
        added.notes,
        ["The name staging was taken, so the new environment is staging-2."]
    );
    let made = fs::read_to_string(folder.join("staging-2.toml")).expect("made");
    assert!(made.contains("name = \"staging-2\""), "{made}");
}

#[test]
fn many_taken_names_make_one_note() {
    let bench = Bench::new();
    let written = shop(&bench);
    let names: Vec<String> = (10..22)
        .map(|n| format!(r#""e{n}": {{"a": "1"}}"#))
        .collect();
    let text = format!("{{{}}}", names.join(","));
    assert!(environments(&bench, &written.root, &text).notes.is_empty());
    let again = environments(&bench, &written.root, &text);
    assert_eq!(again.notes.len(), 1);
    let note = &again.notes[0];
    assert!(note.ends_with("e15-2 and 6 more."), "{note}");
}

#[test]
fn environments_past_what_a_collection_holds_are_reported_not_added() {
    let bench = Bench::new();
    let written = shop(&bench);
    let folder = written.root.join("environments");
    fs::create_dir_all(&folder).expect("folder");
    for n in 0..199 {
        let text = format!("format = 1\nname = \"old{n}\"\n");
        file(&folder, &format!("old{n}.toml"), &text);
    }
    let added = environments(
        &bench,
        &written.root,
        r#"{"x": {"a": "1"}, "y": {"a": "1"}, "z": {"a": "1"}}"#,
    );
    assert_eq!(added.counts.environments, 1);
    assert_eq!(
        added.notes,
        ["A collection holds at most 200 environments; 2 not added."]
    );
    assert_eq!(fs::read_dir(folder).expect("folder").count(), 200);
}

#[test]
fn variables_alone_are_summed_up_in_a_sentence() {
    let bench = Bench::new();
    let only = r#"{"info": {"name": "Bare", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
        "variable": [{"key": "base", "value": "x"}], "item": []}"#;
    let path = file(bench.path(), "bare.json", only);
    let (written, _, bundle) = bench.imported(Kind::Postman, &path);
    let shown = crate::transfer::report::shown(&bundle, &written);
    assert_eq!(shown.summary, "The variables are now in Bare.");
}
