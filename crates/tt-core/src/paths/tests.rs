use std::collections::HashSet;

use super::*;

fn environment(data_dir: Option<&str>) -> Environment {
    Environment {
        data_dir: data_dir.map(OsString::from),
        app_data: Some("C:/roaming".into()),
        local_app_data: Some("C:/local".into()),
        package_root: None,
    }
}

fn all(paths: &AppPaths) -> [PathBuf; 10] {
    [
        paths.settings_file(),
        paths.logs_dir(),
        paths.temp_dir(),
        paths.notes_dir(),
        paths.notes_trash_dir(),
        paths.notes_layout_file(),
        paths.colors_file(),
        paths.capture_temp_dir(),
        paths.history_dir(),
        paths.http_dir(),
    ]
}

#[test]
fn default_paths_are_those_in_the_specs() {
    let paths = AppPaths::resolve(&environment(None)).expect("resolves");
    let expected = [
        "C:/roaming/TinyToys/settings.toml",
        "C:/local/TinyToys/logs",
        "C:/local/TinyToys/temp",
        "C:/roaming/TinyToys/notes",
        "C:/roaming/TinyToys/notes/trash",
        "C:/local/TinyToys/notes-layout.toml",
        "C:/local/TinyToys/colors.toml",
        "C:/local/TinyToys/capture-temp",
        "C:/local/TinyToys/history",
        "C:/local/TinyToys/http",
    ];
    assert_eq!(all(&paths), expected.map(PathBuf::from));
}

#[test]
fn data_dir_holds_everything_without_collisions() {
    let paths = AppPaths::resolve(&environment(Some("D:/data"))).expect("resolves");
    let all = all(&paths);
    assert!(all.iter().all(|path| path.starts_with("D:/data")));
    assert_eq!(all.iter().collect::<HashSet<_>>().len(), all.len());
}

#[test]
fn empty_data_dir_counts_as_unset() {
    assert_eq!(
        AppPaths::resolve(&environment(Some(""))),
        AppPaths::resolve(&environment(None))
    );
}

#[test]
fn missing_variables_are_errors_only_without_a_data_dir() {
    let mut environment = Environment::default();
    assert_eq!(AppPaths::resolve(&environment), Err(PathsError::NoAppData));
    environment.app_data = Some("C:/roaming".into());
    assert_eq!(
        AppPaths::resolve(&environment),
        Err(PathsError::NoLocalAppData)
    );
    environment.data_dir = Some("D:/data".into());
    assert!(AppPaths::resolve(&environment).is_ok());
}

#[test]
fn a_package_keeps_everything_under_its_own_folder() {
    let mut packaged = environment(None);
    packaged.package_root = Some("C:/package/LocalState".into());
    // AppData is not needed there
    packaged.app_data = None;
    packaged.local_app_data = None;
    let paths = AppPaths::resolve(&packaged).expect("resolves");
    for path in all(&paths) {
        assert!(path.starts_with("C:/package/LocalState"), "{path:?}");
    }
}

#[test]
fn the_data_folder_variable_wins_over_the_package() {
    let mut packaged = environment(Some("D:/data"));
    packaged.package_root = Some("C:/package/LocalState".into());
    let paths = AppPaths::resolve(&packaged).expect("resolves");
    assert_eq!(
        paths,
        AppPaths::resolve(&environment(Some("D:/data"))).expect("resolves")
    );
}
