use std::io::Read;
use std::process::Command;

use super::*;

/// Junctions need no administrator rights.
fn junction(link: &Path, target: &Path) {
    let made = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .expect("mklink");
    assert!(made.status.success());
}

fn folders() -> (tempfile::TempDir, PathBuf) {
    let folder = tempfile::tempdir().expect("folder");
    let root = fs::canonicalize(folder.path()).expect("canonical");
    (folder, root)
}

fn plain(path: &Path) -> PathBuf {
    let text = path.to_str().expect("text");
    PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text))
}

#[test]
fn a_junction_is_resolved_to_where_the_file_really_is() {
    let (_folder, root) = folders();
    fs::create_dir(root.join("real")).expect("dir");
    fs::write(root.join("real").join("body.json"), "content").expect("write");
    junction(&plain(&root.join("shortcut")), &plain(&root.join("real")));

    let mut opened = open_local(&plain(&root).join("shortcut").join("body.json")).expect("open");

    assert_eq!(opened.path, root.join("real").join("body.json"));
    let mut text = String::new();
    opened.file.read_to_string(&mut text).expect("read");
    assert_eq!(text, "content");
}

#[test]
fn network_and_device_paths_are_refused_unopened() {
    for path in [
        r"\\server.invalid\share\file",
        r"\\?\UNC\server.invalid\share\file",
        r"\\.\PhysicalDrive0",
        r"\\?\Volume{00000000-0000-0000-0000-000000000000}\file",
    ] {
        assert!(
            matches!(open_local(Path::new(path)), Err(OpenError::Network)),
            "{path}"
        );
    }
    assert!(matches!(
        open_local(Path::new("relative")),
        Err(OpenError::Invalid)
    ));
    assert!(matches!(
        open_local(Path::new(r"C:drive-relative")),
        Err(OpenError::Invalid)
    ));
}

#[test]
fn a_folder_or_a_missing_file_does_not_open() {
    let (_folder, root) = folders();
    assert!(open_local(&plain(&root)).is_err());
    assert!(matches!(
        open_local(&plain(&root).join("none")),
        Err(OpenError::Io(io::ErrorKind::NotFound))
    ));
}

#[test]
fn a_collection_gives_only_what_is_inside_it() {
    let (_folder, root) = folders();
    let collection = root.join("collection");
    fs::create_dir_all(collection.join("files")).expect("dir");
    fs::write(collection.join("files").join("a.txt"), "a").expect("write");
    fs::write(root.join("secret.txt"), "s").expect("write");
    junction(&plain(&collection.join("out")), &plain(&root));
    junction(
        &plain(&collection.join("in")),
        &plain(&collection.join("files")),
    );

    let inside = plain(&collection).join("in").join("a.txt");
    let opened = open_in_collection(&collection, &inside).expect("open");
    assert_eq!(opened.path, collection.join("files").join("a.txt"));
    for path in [
        root.join("secret.txt"),
        collection.join("out").join("secret.txt"),
        collection
            .join("files")
            .join("..")
            .join("..")
            .join("secret.txt"),
        collection.clone(),
    ] {
        let refused = open_in_collection(&collection, &plain(&path));
        assert!(matches!(refused, Err(OpenError::Outside)), "{path:?}");
    }
}

/// A real share: the administrative one of this PC.
#[test]
fn a_collection_on_a_share_gives_its_own_files_and_nothing_else() {
    let (_folder, root) = folders();
    let collection = root.join("collection");
    fs::create_dir(&collection).expect("dir");
    fs::write(collection.join("a.txt"), "a").expect("write");
    fs::write(root.join("secret.txt"), "s").expect("write");
    let local = plain(&root);
    let text = local.to_str().expect("text");
    let shared = PathBuf::from(format!(r"\\localhost\{}${}", &text[..1], &text[2..]));
    if !shared.exists() {
        println!("skipped: the administrative share can't be reached");
        return;
    }
    let collection = shared.join("collection");

    let mut opened = open_in_collection(&collection, &collection.join("a.txt")).expect("open");
    let mut content = String::new();
    opened.file.read_to_string(&mut content).expect("read");
    assert_eq!(content, "a");
    assert!(matches!(
        open_in_collection(&collection, &shared.join("secret.txt")),
        Err(OpenError::Outside)
    ));
    assert!(matches!(
        open_local(&collection.join("a.txt")),
        Err(OpenError::Network)
    ));
}
