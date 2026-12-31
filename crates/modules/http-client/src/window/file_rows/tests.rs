use std::path::{Path, PathBuf};

use super::file_rows;

#[test]
fn outside_and_dot_files_come_first_and_each_once() {
    let root = Path::new(r"\\?\C:\work\api");
    let paths = [
        r"\\?\C:\work\api\a.png",
        r"\\?\C:\work\api\.env",
        r"\\?\C:\Users\me\b.txt",
        r"\\?\C:\work\api\a.png",
        r"\\?\C:\Users\me\.ssh\id_rsa",
    ]
    .map(PathBuf::from);
    let rows = file_rows(&paths, Some(root));
    let shown: Vec<&str> = rows.iter().map(|(_, path)| path.as_str()).collect();
    assert_eq!(
        shown,
        [
            r"C:\Users\me\.ssh\id_rsa",
            r"C:\Users\me\b.txt",
            r"C:\work\api\.env",
            r"C:\work\api\a.png",
        ]
    );
}
