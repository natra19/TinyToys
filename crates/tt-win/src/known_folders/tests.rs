use std::ffi::OsString;

use super::*;

fn environment(data_dir: Option<&str>) -> Environment {
    Environment {
        data_dir: data_dir.map(OsString::from),
        ..Environment::default()
    }
}

fn known(folder: UserFolder) -> Result<PathBuf, FolderError> {
    Ok(Path::new(r"E:\Moved").join(folder.name()))
}

fn folder(kind: CaptureFolder, setting: &str, data_dir: Option<&str>) -> PathBuf {
    resolve(kind, setting, &environment(data_dir), known).expect("resolves")
}

#[test]
fn the_default_is_tinytoys_in_the_known_folder() {
    assert_eq!(
        folder(CaptureFolder::Screenshots, "", None),
        Path::new(r"E:\Moved\Pictures\TinyToys")
    );
    assert_eq!(
        folder(CaptureFolder::Recordings, "", Some("")),
        Path::new(r"E:\Moved\Videos\TinyToys")
    );
}

#[test]
fn a_data_dir_replaces_the_known_folders() {
    assert_eq!(
        folder(CaptureFolder::Screenshots, "", Some(r"C:\t")),
        Path::new(r"C:\t\Pictures")
    );
    assert_eq!(
        folder(CaptureFolder::Recordings, "", Some(r"C:\t")),
        Path::new(r"C:\t\Videos")
    );
}

#[test]
fn the_setting_wins_and_must_be_a_full_path() {
    assert_eq!(
        folder(CaptureFolder::Screenshots, r"D:\Ảnh", Some(r"C:\t")),
        Path::new(r"D:\Ảnh")
    );
    for setting in ["shots", r"\shots", "D:shots"] {
        let refused = resolve(
            CaptureFolder::Screenshots,
            setting,
            &environment(None),
            known,
        );
        assert!(matches!(refused, Err(FolderError::Relative)), "{setting}");
    }
}

#[test]
fn windows_knows_the_three_folders() {
    for kind in [
        UserFolder::Pictures,
        UserFolder::Videos,
        UserFolder::Documents,
    ] {
        assert!(user_folder(kind).expect("known").is_absolute());
    }
}
