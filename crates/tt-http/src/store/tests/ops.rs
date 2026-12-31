use super::*;
use crate::model::Environment;
use crate::store::files::FileError;

#[test]
fn a_collection_is_made_loaded_and_ordered() {
    let (_temporary, dir) = collection();
    let books = dir
        .create_folder(&RelPath::root(), &folder("Books & Co"), &mut Nothing)
        .expect("folder");
    let b = dir
        .create_request(&books.path, &request("B"), &mut Nothing)
        .expect("b");
    let a = dir
        .create_request(&books.path, &request("A"), &mut Nothing)
        .expect("a");
    dir.create_environment(
        &Environment {
            format: 1,
            name: "Local".to_owned(),
            variables: Vec::new(),
        },
        &mut Nothing,
    )
    .expect("environment");

    assert_eq!(books.path.to_string(), "books-co");
    let tree = dir.load();
    assert_eq!(tree.name, "Books");
    assert_eq!(
        tree.environments[0].path.to_string(),
        "environments/local.toml"
    );
    let Node::Folder(found) = &tree.children[0] else {
        panic!("a folder");
    };
    let names = |nodes: &[Node]| -> Vec<String> {
        nodes.iter().map(|n| n.path().name().to_owned()).collect()
    };
    assert_eq!(names(&found.children), ["a.toml", "b.toml"]);

    dir.reorder(
        &books.path,
        &["b.toml".into(), "gone".into(), "a.toml".into()],
    )
    .expect("reorder");
    let c = dir
        .create_request(&books.path, &request("c"), &mut Nothing)
        .expect("c");
    let order = dir
        .read::<Folder>(&rel("books-co/folder.toml"))
        .expect("read")
        .model
        .order;
    assert_eq!(order, ["b.toml", "a.toml", "c.toml"]);
    assert!(a.order_saved && b.order_saved && c.order_saved);
}

#[test]
fn a_save_never_overwrites_what_changed_on_disk() {
    let (_temporary, dir) = collection();
    let made = dir
        .create_request(&RelPath::root(), &request("One"), &mut Nothing)
        .expect("create");
    let mine = {
        let mut mine = request("One");
        mine.url = "https://mine.test".to_owned();
        mine
    };
    let theirs = text(&dir, "one.toml").replace("example.test", "theirs.test");
    put(&dir, "one.toml", &theirs);

    assert_eq!(dir.state(&made.path, made.stamp), DiskState::Changed);
    let conflict = dir.save(&made.path, &mine, Expected::Unchanged(made.stamp));
    assert!(matches!(conflict, Err(StoreError::Changed { .. })));
    assert_eq!(text(&dir, "one.toml"), theirs);

    let stamp = dir
        .save(&made.path, &mine, Expected::Overwrite)
        .expect("overwrite");
    assert_eq!(dir.state(&made.path, stamp), DiskState::Unchanged);

    fs::remove_file(made.path.under(dir.root())).expect("remove");
    assert_eq!(dir.state(&made.path, stamp), DiskState::Removed);
    assert!(matches!(
        dir.save(&made.path, &mine, Expected::Unchanged(stamp)),
        Err(StoreError::Removed)
    ));
    dir.save_again(&made.path, &mine).expect("save again");
    assert!(matches!(
        dir.save_again(&made.path, &mine),
        Err(StoreError::Exists)
    ));
}

#[test]
fn a_failed_write_at_any_step_leaves_the_old_file_and_no_rest() {
    let (_temporary, dir) = collection();
    let made = dir
        .create_request(&RelPath::root(), &request("One"), &mut Nothing)
        .expect("create");
    let before = text(&dir, "one.toml");
    let files = listing(dir.root());
    let mut changed = request("One");
    changed.url = "https://changed.test/a-much-longer-address".to_owned();

    for step in [Step::Create, Step::Write, Step::Sync, Step::Place] {
        let saved = failing(step, 0, || {
            dir.save(&made.path, &changed, Expected::Unchanged(made.stamp))
        });
        assert!(matches!(saved, Err(StoreError::Io(_))), "{step:?}");
        assert_eq!(text(&dir, "one.toml"), before, "{step:?}");

        let created = failing(step, 0, || {
            dir.create_request(&RelPath::root(), &request("Two"), &mut Nothing)
        });
        assert!(created.is_err(), "{step:?}");
        let made_folder = failing(step, 0, || {
            dir.create_folder(&RelPath::root(), &folder("F"), &mut Nothing)
        });
        assert!(made_folder.is_err(), "{step:?}");
        let made_collection = failing(step, 0, || {
            CollectionDir::create(dir.root(), "Sub", [1; 16], MOVE)
        });
        assert!(made_collection.is_err(), "{step:?}");
        assert_eq!(listing(dir.root()), files, "{step:?}");
    }
}

#[test]
fn a_rename_or_move_that_fails_leaves_everything_as_it_was() {
    let (_temporary, dir) = collection();
    let books = dir
        .create_folder(&RelPath::root(), &folder("Books"), &mut Nothing)
        .expect("folder");
    let made = dir
        .create_request(&RelPath::root(), &request("One"), &mut Nothing)
        .expect("create");
    let before = text(&dir, "one.toml");
    let files = listing(dir.root());

    for step in [Step::Write, Step::Place, Step::Rename] {
        assert!(failing(step, 0, || dir.rename(&made.path, "Two", &mut Nothing)).is_err());
        assert_eq!(text(&dir, "one.toml"), before, "{step:?}");
        assert!(failing(step, 0, || dir.rename(&books.path, "Shelf", &mut Nothing)).is_err());
        assert!(
            failing(step, 0, || dir.duplicate(&made.path, &mut Nothing)).is_err()
                || step == Step::Rename
        );
        assert!(failing(step, 0, || dir.duplicate(&books.path, &mut Nothing)).is_err());
        if step == Step::Rename {
            dir.delete_permanently(&rel("one-copy.toml"))
                .expect("remove the copy");
            assert!(
                failing(step, 0, || dir.move_to(
                    &made.path,
                    &books.path,
                    None,
                    &mut Nothing
                ))
                .is_err()
            );
        }
        assert_eq!(listing(dir.root()), files, "{step:?}");
    }
}

#[test]
fn rename_move_and_duplicate_keep_content_and_order() {
    let (_temporary, dir) = collection();
    let books = dir
        .create_folder(&RelPath::root(), &folder("Books"), &mut Nothing)
        .expect("folder");
    put(&dir, "one.toml", "# keep me\nformat = 1\nname = \"One\"\n");
    put(&dir, "z.toml", "format = 1\nname = \"z\"\n");
    dir.reorder(
        &RelPath::root(),
        &["z.toml".into(), "one.toml".into(), "books".into()],
    )
    .expect("reorder");

    let renamed = dir
        .rename(&rel("one.toml"), "Second One", &mut Nothing)
        .expect("rename");
    assert_eq!(renamed.to.to_string(), "second-one.toml");
    assert!(text(&dir, "second-one.toml").starts_with("# keep me"));
    let root_order = || {
        dir.read::<crate::model::Collection>(&rel("collection.toml"))
            .expect("read")
            .model
            .order
    };
    assert_eq!(root_order(), ["z.toml", "second-one.toml", "books"]);

    let copy = dir.duplicate(&renamed.to, &mut Nothing).expect("duplicate");
    assert_eq!(copy.path.to_string(), "second-one-copy.toml");
    assert!(text(&dir, "second-one-copy.toml").contains("Second One copy"));
    assert_eq!(root_order()[2], "second-one-copy.toml");

    let moved = dir
        .move_to(&renamed.to, &books.path, Some(0), &mut Nothing)
        .expect("move");
    assert_eq!(moved.to.to_string(), "books/second-one.toml");
    assert_eq!(root_order(), ["z.toml", "second-one-copy.toml", "books"]);

    let folder_copy = dir
        .duplicate(&books.path, &mut Nothing)
        .expect("duplicate folder");
    assert_eq!(folder_copy.path.to_string(), "books-copy");
    assert!(text(&dir, "books-copy/second-one.toml").contains("keep me"));

    // A clash ignoring case gets a number; the title stays.
    let again = dir
        .create_request(&books.path, &request("SECOND one"), &mut Nothing)
        .expect("clash");
    assert_eq!(again.path.to_string(), "books/second-one-2.toml");

    assert!(matches!(
        dir.move_to(&books.path, &books.path, None, &mut Nothing),
        Err(StoreError::NotAllowed)
    ));
}

#[test]
fn newer_files_are_never_renamed_moved_or_deleted() {
    let (_temporary, dir) = collection();
    put(&dir, "a/b/new.toml", "format = 2\nname = \"n\"\n");
    let bin = Bin::default();
    let newer = |result: Result<(), StoreError>| {
        assert!(
            matches!(result, Err(StoreError::File(FileError::Newer(2)))),
            "{result:?}"
        );
    };
    for path in [rel("a/b/new.toml"), rel("a")] {
        newer(dir.rename(&path, "x", &mut Nothing).map(drop));
        newer(dir.delete(&path, &bin).map(drop));
        newer(dir.delete_permanently(&path).map(drop));
        newer(dir.duplicate(&path, &mut Nothing).map(drop));
    }
    newer(
        dir.move_to(&rel("a/b"), &RelPath::root(), None, &mut Nothing)
            .map(drop),
    );
    newer(
        dir.save(&rel("a/b/new.toml"), &request("n"), Expected::Overwrite)
            .map(drop),
    );
    assert!(bin.taken.borrow().is_empty());
}

#[test]
fn a_broken_file_is_left_alone_even_when_overwriting() {
    let (_temporary, dir) = collection();
    let broken = "format = 1\nurl = [\n";
    put(&dir, "bad.toml", broken);

    let tree = dir.load();
    let Node::Request(node) = &tree.children[0] else {
        panic!("a request");
    };
    assert!(matches!(
        node.file,
        Err(FileError::Invalid { line: 2.., .. })
    ));
    assert!(
        dir.save(&node.path, &request("x"), Expected::Overwrite)
            .is_err()
    );
    assert!(dir.rename(&node.path, "other", &mut Nothing).is_err());
    assert_eq!(text(&dir, "bad.toml"), broken);
}

#[test]
fn delete_recycles_or_says_that_it_cannot() {
    let (_temporary, dir) = collection();
    let made = dir
        .create_request(&RelPath::root(), &request("One"), &mut Nothing)
        .expect("create");
    dir.reorder(&RelPath::root(), &["one.toml".into()])
        .expect("reorder");

    let full = Bin {
        full: true,
        ..Bin::default()
    };
    assert_eq!(
        dir.delete(&made.path, &full).expect("delete"),
        Deleted::NoRecycleBin
    );
    assert!(made.path.under(dir.root()).exists());

    let bin = Bin::default();
    let done = dir.delete(&made.path, &bin).expect("delete");
    assert_eq!(done, Deleted::Done { order_saved: true });
    assert!(!text(&dir, "collection.toml").contains("one.toml"));

    for never in ["", "collection.toml", "environments", "a/folder.toml"] {
        put(&dir, "a/folder.toml", "format = 1\n");
        fs::create_dir_all(dir.root().join("environments")).expect("folder");
        assert!(dir.delete(&rel(never), &bin).is_err(), "{never}");
    }
}

#[test]
fn a_thousand_requests_load_quickly() {
    let (_temporary, dir) = collection();
    let mut full = request("r");
    full.headers = vec![row("Accept", "application/json"), row("X-A", "{{a}}")];
    let bytes = crate::store::files::render_new(&full).expect("render");
    for folder in 0..20 {
        fs::create_dir(dir.root().join(format!("f{folder:02}"))).expect("folder");
        for file in 0..50 {
            let path = dir
                .root()
                .join(format!("f{folder:02}"))
                .join(format!("r{file:02}.toml"));
            fs::write(path, &bytes).expect("write");
        }
    }
    let started = std::time::Instant::now();
    let tree = dir.load();
    let elapsed = started.elapsed();

    println!("loaded 1000 requests in {elapsed:?}");
    // The first read of a new file also waits for the virus scanner.
    let started = std::time::Instant::now();
    let again = dir.load();
    println!("loaded them again in {:?}", started.elapsed());
    assert_eq!(again.children.len(), 20);
    assert_eq!(tree.children.len(), 20);
    assert!(!tree.truncated);
    assert!(elapsed.as_secs() < 30);
}
