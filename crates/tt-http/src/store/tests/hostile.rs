use std::process::Command;

use super::*;
use crate::store::files::FileError;
use crate::store::names::slug;
use crate::store::trust::{Reference, classify_reference, is_inside};

/// Junctions need no administrator rights.
fn junction(link: &Path, target: &Path) {
    let plain = |path: &Path| crate::store::trust::simplified(path);
    let made = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(plain(link))
        .arg(plain(target))
        .output()
        .expect("mklink");
    assert!(made.status.success());
}

#[test]
fn titles_become_safe_names() {
    for (title, name) in [
        ("List Books", "list-books"),
        ("  ../..\\etc  ", "etc"),
        ("Đường DẪN số 2", "đường-dẫn-số-2"),
        ("e\u{301}", "é"),
        ("हिन्दी", "हिन्दी"),
        ("CON", "con-1"),
        ("com¹", "com¹-1"),
        ("lpt0", "lpt0-1"),
        ("Folder", "folder-1"),
        ("environments", "environments-1"),
        ("...", "request"),
    ] {
        assert_eq!(slug(title, "request"), name, "{title}");
    }
    assert_eq!(slug(&"ab ".repeat(40), "x").chars().count(), 59);
}

#[test]
fn hostile_paths_are_not_paths() {
    for text in [
        "..",
        "a/..",
        "/a",
        "a//b",
        "a\\b",
        "C:",
        "a/b:stream",
        "a.",
        "a ",
        "a\0b",
    ] {
        assert!(RelPath::parse(text).is_none(), "{text:?}");
    }
    assert!(RelPath::root().join("..").is_none());
}

#[test]
fn links_are_not_followed_read_written_or_deleted_through() {
    let (temporary, dir) = collection();
    let outside = temporary.path().join("outside");
    fs::create_dir(&outside).expect("folder");
    fs::write(
        outside.join("victim.toml"),
        "format = 1\nname = \"victim\"\n",
    )
    .expect("write");
    let books = dir
        .create_folder(&RelPath::root(), &folder("Books"), &mut Nothing)
        .expect("folder");
    junction(&dir.root().join("books").join("out"), &outside);
    junction(&dir.root().join("loop"), dir.root());
    junction(&dir.root().join("environments"), &outside);

    let tree = dir.load();
    assert_eq!((tree.links_outside, tree.links_inside), (2, 1));
    assert!(tree.environments.is_empty());
    let Node::Folder(found) = &tree.children[0] else {
        panic!("a folder");
    };
    assert!(found.children.is_empty());
    assert_eq!(tree.children.len(), 1);

    let through = rel("books/out/victim.toml");
    let outside_error = |result: Result<(), StoreError>| {
        assert!(matches!(result, Err(StoreError::Outside)), "{result:?}");
    };
    outside_error(dir.read::<Request>(&through).map(drop));
    outside_error(
        dir.save(&through, &request("x"), Expected::Overwrite)
            .map(drop),
    );
    outside_error(
        dir.create_request(&rel("books/out"), &request("x"), &mut Nothing)
            .map(drop),
    );
    outside_error(
        dir.save_again(&rel("books/out/new.toml"), &request("x"))
            .map(drop),
    );
    outside_error(dir.delete(&through, &Bin::default()).map(drop));
    outside_error(dir.delete(&rel("books/out"), &Bin::default()).map(drop));
    outside_error(dir.rename(&rel("books/out"), "x", &mut Nothing).map(drop));
    let environment = crate::model::Environment {
        format: 1,
        name: "e".to_owned(),
        variables: Vec::new(),
    };
    outside_error(dir.create_environment(&environment, &mut Nothing).map(drop));

    // Copying and deleting the folder that holds the link leaves its target alone.
    let copy = dir.duplicate(&books.path, &mut Nothing).expect("duplicate");
    assert!(!copy.path.under(dir.root()).join("out").exists());
    dir.delete_permanently(&books.path).expect("delete");
    assert_eq!(listing(&outside), ["victim.toml"]);
}

#[test]
fn a_tree_that_is_too_deep_or_too_large_is_cut() {
    let (_temporary, dir) = collection();
    let deep = ["d"; 14].join("/");
    put(&dir, &format!("{deep}/r.toml"), "format = 1\n");
    put(&dir, "d/r.toml", "format = 1\n");
    let big = put(&dir, "big.toml", "format = 1\n");
    fs::File::options()
        .write(true)
        .open(big)
        .and_then(|file| file.set_len(MAX_FILE + 1))
        .expect("grow");
    put(&dir, "other/collection.toml", "format = 1\n");
    put(&dir, ".git/config.toml", "format = 1\n");

    let tree = dir.load();
    assert!(tree.truncated);
    let paths: Vec<String> = tree.children.iter().map(|n| n.path().to_string()).collect();
    assert_eq!(paths, ["big.toml", "d"]);
    let Node::Request(node) = &tree.children[0] else {
        panic!("a request");
    };
    assert!(matches!(node.file, Err(FileError::TooLarge)));
    let mut level = &tree.children[1];
    let mut depth = 0;
    while let Node::Folder(folder) = level {
        depth += 1;
        match folder
            .children
            .iter()
            .find(|n| matches!(n, Node::Folder(_)))
        {
            Some(next) => level = next,
            None => break,
        }
    }
    assert_eq!(depth, MAX_DEPTH);
    assert!(matches!(
        dir.create_folder(&rel(&["d"; 10].join("/")), &folder("x"), &mut Nothing),
        Err(StoreError::TooDeep)
    ));
}

#[test]
fn a_collection_holds_at_most_five_thousand_requests() {
    let (_temporary, dir) = collection();
    for file in 0..=MAX_REQUESTS {
        fs::write(dir.root().join(format!("{file}.toml")), "format = 1\n").expect("write");
    }
    let tree = dir.load();
    assert_eq!(tree.children.len(), MAX_REQUESTS);
    assert!(tree.truncated);
    assert!(matches!(
        dir.create_request(&RelPath::root(), &request("x"), &mut Nothing),
        Err(StoreError::TooLarge)
    ));
}

#[test]
fn long_and_reserved_names_on_disk_work() {
    let (_temporary, dir) = collection();
    let long = "n".repeat(60);
    let mut parent = RelPath::root();
    for _ in 0..6 {
        parent = dir
            .create_folder(&parent, &folder(&long), &mut Nothing)
            .expect("folder")
            .path;
    }
    let made = dir
        .create_request(&parent, &request("nul"), &mut Nothing)
        .expect("request");
    assert_eq!(made.path.name(), "nul-1.toml");
    assert!(made.path.under(dir.root()).as_os_str().len() > 300);
    dir.save(
        &made.path,
        &request("nul2"),
        Expected::Unchanged(made.stamp),
    )
    .expect("save");
}

#[test]
fn file_references_are_judged_by_their_text() {
    let root = Path::new(r"\\?\C:\work\collection");
    let inside = |text: &str| matches!(classify_reference(root, text), Reference::Inside(_));
    let outside = |text: &str| matches!(classify_reference(root, text), Reference::Outside(_));
    assert!(inside("files/a.png"));
    assert!(inside(r"C:\WORK\Collection\a.png"));
    assert!(inside("a/../b.png"));
    for text in [
        "../secret.txt",
        "a/../../x",
        r"C:\Users\x",
        r"\Windows\x",
        r"D:\x",
    ] {
        assert!(outside(text), "{text}");
    }
    for text in [
        r"\\server\share\a",
        "//server/share/a",
        r"\\?\C:\x",
        r"\\.\pipe\x",
    ] {
        assert_eq!(classify_reference(root, text), Reference::Network, "{text}");
    }
    for text in ["", "C:x", "a:stream", "nul", "dir/CON.txt", "a./b"] {
        assert_eq!(classify_reference(root, text), Reference::Invalid, "{text}");
    }
    assert!(!is_inside(root, Path::new(r"C:\work\collection-2\x")));
    assert!(!is_inside(root, root));
}
