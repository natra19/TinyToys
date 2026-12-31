use super::*;

/// Leaves one small file, made here, in the Recycle Bin; the bin is never listed or emptied.
#[test]
fn a_file_of_a_fixed_drive_goes_to_the_bin() {
    let folder = tempfile::tempdir().expect("folder");
    let file = folder.path().join("tinytoys-recycle-test.txt");
    std::fs::write(&file, "made by a TinyToys test").expect("write");

    let outcome = recycle(&file).expect("recycle");

    assert_eq!(outcome, Recycle::Recycled);
    assert!(!file.exists());
}

#[test]
fn a_missing_file_is_an_error() {
    let folder = tempfile::tempdir().expect("folder");
    let error = recycle(&folder.path().join("none")).expect_err("missing");
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

#[test]
fn a_network_path_has_no_bin() {
    assert_eq!(
        shell_path(Path::new(r"\\?\UNC\server\share\x")).expect("path"),
        None
    );
    assert_eq!(
        shell_path(Path::new(r"\\server\share\x")).expect("path"),
        None
    );
}

#[test]
fn a_name_the_shell_would_change_is_refused() {
    assert!(shell_path(Path::new(r"\\?\C:\folder\file.")).is_err());
    assert!(shell_path(Path::new(r"C:\folder \file")).is_err());
    assert!(shell_path(Path::new("relative")).is_err());
}

#[test]
fn the_sink_stops_a_delete_that_would_be_permanent() {
    for (flags, allowed) in [
        (0, false),
        // Every other transfer flag set.
        (!(TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32), false),
        (TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32, true),
    ] {
        let refused = Arc::new(AtomicBool::new(false));
        let sink: IFileOperationProgressSink = Sink {
            refused: Arc::clone(&refused),
        }
        .into();
        // SAFETY: our own object; the item is not read by the sink.
        let answer = unsafe { sink.PreDeleteItem(flags, None) };
        assert_eq!(answer.is_ok(), allowed, "{flags:#x}");
        assert_eq!(refused.load(Ordering::SeqCst), !allowed, "{flags:#x}");
    }
}

/// The real shell on a place without a Recycle Bin: the administrative share of this PC, past
/// the check of the drive type. If the guard failed, only the file made here would be gone.
#[test]
fn the_shell_keeps_a_file_that_it_could_only_delete_for_good() {
    let folder = tempfile::tempdir().expect("folder");
    let file = folder.path().join("tinytoys-no-bin-test.txt");
    std::fs::write(&file, "made by a TinyToys test").expect("write");
    let text = file.to_str().expect("text");
    let shared = PathBuf::from(format!(r"\\localhost\{}${}", &text[..1], &text[2..]));
    if !shared.exists() {
        println!("skipped: the administrative share can't be reached");
        return;
    }

    let outcome = in_apartment(&shared).expect("delete");

    assert_eq!(outcome, Recycle::NotPossible);
    assert!(file.exists());
}

#[test]
fn a_path_past_max_path_goes_to_the_bin() {
    let folder = tempfile::tempdir().expect("folder");
    let mut path = std::fs::canonicalize(folder.path()).expect("canonical");
    for _ in 0..5 {
        path.push("n".repeat(60));
    }
    std::fs::create_dir_all(&path).expect("folders");
    path.push("tinytoys-recycle-test.txt");
    std::fs::write(&path, "made by a TinyToys test").expect("write");
    assert!(path.as_os_str().len() > 300);

    assert_eq!(recycle(&path).expect("recycle"), Recycle::Recycled);
    assert!(!path.exists());
}
