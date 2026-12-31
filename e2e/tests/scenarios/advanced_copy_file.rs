//! AP-17: paste as a file, into an Explorer window this test opens on its own folder and
//! closes again by its handle.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};

use e2e::{App, Window, explorer_windows, wait_for};
use tt_win::clipboard::{self, Item};

use crate::advanced_copy::*;

fn clipboard_has_files() -> bool {
    clipboard::read(clipboard::READ_TIMEOUT).is_ok_and(|content| !content.files.is_empty())
}

struct Folder {
    window: Window,
    path: tempfile::TempDir,
}

impl Drop for Folder {
    fn drop(&mut self) {
        self.window.close();
    }
}

/// `None` when Explorer showed the folder in a window that existed before.
fn open_folder() -> Option<Folder> {
    let path = tempfile::Builder::new()
        .prefix("tt-ap17-")
        .tempdir()
        .expect("folder");
    let name = path.path().file_name()?.to_string_lossy().into_owned();
    let existing: Vec<isize> = explorer_windows().iter().map(Window::handle).collect();
    Command::new("explorer.exe")
        .arg(path.path())
        .status()
        .expect("explorer");
    let window = wait_for("the folder window", || {
        explorer_windows()
            .into_iter()
            .find(|window| window.title().contains(&name))
    });
    (!existing.contains(&window.handle())).then_some(Folder { window, path })
}

fn files_with(folder: &Path, extension: &str) -> Option<PathBuf> {
    fs::read_dir(folder)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| {
            path.extension().is_some_and(|e| e == extension)
                && path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("TinyToys_"))
        })
}

fn paste_file(bench: &Bench, app: &App, folder: &Folder, key: u16, extension: &str) -> Vec<u8> {
    folder.window.activate(&bench.desk);
    bench.hotkey(&folder.window.target(), key);
    let start = Instant::now();
    let file = loop {
        if let Some(file) = files_with(folder.path.path(), extension) {
            break file;
        }
        let made = files_with(&app.data_dir().join("temp"), extension).is_some();
        assert!(
            start.elapsed() < e2e::TIMEOUT,
            "no .{extension} file in the folder; made by the app: {made}; the clipboard still \
             holds a file: {}",
            clipboard_has_files()
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    wait_for("the file to be written", || {
        fs::read(&file).ok().filter(|bytes| !bytes.is_empty())
    })
}

#[test]
#[ignore = "uses the real desktop"]
fn ap17_paste_as_txt_html_and_png_file() {
    let Some(bench) = Bench::new("AP-17") else {
        return;
    };
    let app = App::launch("AP-17", &settings("restore_delay_ms = 3000\n"));
    // a file of an earlier day must go at the next file paste
    let temp = app.data_dir().join("temp");
    fs::create_dir_all(&temp).expect("temp folder");
    let old = temp.join("TinyToys_old.txt");
    let file = fs::File::create(&old).expect("old file");
    let day = Duration::from_secs(25 * 60 * 60);
    file.set_modified(SystemTime::now() - day)
        .expect("set the age");
    drop(file);

    put(vec![Item::Text("Tiếng Việt 漢字".into())]);
    let before = formats();
    // a window for each format: a second paste into the same one did not always arrive
    let Some(folder) = open_folder() else {
        bench
            .desk
            .skip("Explorer reused a window that is not the test's");
        return;
    };
    let text = paste_file(&bench, &app, &folder, TXT_FILE, "txt");
    let text = String::from_utf8(text).expect("UTF-8");
    assert_eq!(text.trim_start_matches('\u{feff}'), "Tiếng Việt 漢字");
    wait_restored(&before);
    // the app ignores a hotkey until that run has ended
    let_pass(Duration::from_millis(500));
    assert!(!old.exists(), "the old temporary file is still there");

    put(vec![Item::Text("x".into()), html("<p><b>đậm</b></p>")]);
    let before = formats();
    let Some(folder) = open_folder() else {
        bench
            .desk
            .skip("Explorer reused a window: .html and .png not verified");
        return;
    };
    let page = paste_file(&bench, &app, &folder, HTML_FILE, "html");
    assert!(String::from_utf8_lossy(&page).contains("<b>đậm</b>"));
    wait_restored(&before);
    // the app ignores a hotkey until that run has ended
    let_pass(Duration::from_millis(500));

    let mut image = Vec::new();
    let mut encoder = png::Encoder::new(&mut image, 2, 2);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    writer.write_image_data(&[90; 12]).expect("png data");
    drop(writer);
    put(vec![Item::Png(image.clone())]);
    let before = formats();
    let Some(folder) = open_folder() else {
        bench
            .desk
            .skip("Explorer reused a window: .png not verified");
        return;
    };
    assert_eq!(paste_file(&bench, &app, &folder, PNG_FILE, "png"), image);
    wait_restored(&before);
}
