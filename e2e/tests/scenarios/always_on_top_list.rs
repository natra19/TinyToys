//! AOT-07: the list on the page; and the pictures of a pinned window.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use e2e::{App, Desk, Window, evidence_dir, wait_until};
use tt_win::pins::probe;
use tt_win::window_style::Rect;

use crate::advanced_copy::{front, let_pass, wait_notice};
use crate::always_on_top::*;

#[track_caller]
fn row_says(window: &Window, id: &str, title: &str) {
    wait_until(&format!("{id} to name {title}"), || {
        window
            .try_element(id)
            .is_some_and(|e| e.name() == format!("Unpin {title}"))
    });
}

#[test]
#[ignore = "uses the real desktop"]
fn aot07_the_list_matches_the_windows() {
    let Some(desk) = Desk::acquire("AOT-07") else {
        return;
    };
    let first = Target::open((150, 150));
    let second = Target::open((850, 150));
    let app = App::launch("AOT-07", &settings(&[], "light"));
    let window = page(&desk, &app);
    assert_eq!(rows(&window), 0);
    pin(&desk, &app, &first);
    pin(&desk, &app, &second);
    row_says(&window, "unpin-0", &first.title);
    row_says(&window, "unpin-1", &second.title);

    window.click(&desk, "unpin-0");
    wait_until("only the second to stay pinned", || {
        first.is_free() && second.is_pinned() && borders(&app).len() == 1
    });
    row_says(&window, "unpin-0", &second.title);
    assert_eq!(rows(&window), 1);

    pin(&desk, &app, &first);
    window.activate(&desk);
    window.click(&desk, "unpin-all");
    wait_free(&app, &[&first, &second]);
    wait_until("an empty list", || rows(&window) == 0);

    pin(&desk, &app, &first);
    window.activate(&desk);
    let exe = test_exe();
    window.click(&desk, "excluded-app-name");
    wait_until("the field to have the focus", || {
        window.element("excluded-app-name").has_focus()
    });
    window.type_text(&desk, &exe);
    window.click(&desk, "add-excluded-app");
    wait_free(&app, &[&first]);
    wait_until("the list without it", || rows(&window) == 0);
    window.element("remove-excluded-0");
    assert!(app.settings_text().contains(&exe));
    hotkey(&desk, &first);
    wait_notice(&app, &format!("{exe} is excluded."));
    assert!(first.is_free());
}

/// A picture of a part of the screen. The caller makes sure only its own windows are there.
fn capture(area: Rect, file: &Path) {
    let script = format!(
        "Add-Type -Name U -Namespace T -MemberDefinition '[DllImport(\"user32.dll\")] \
         public static extern bool SetProcessDPIAware();'; $null = [T.U]::SetProcessDPIAware(); \
         Add-Type -AssemblyName System.Drawing; \
         $b = New-Object System.Drawing.Bitmap({w}, {h}); \
         $g = [System.Drawing.Graphics]::FromImage($b); \
         $g.CopyFromScreen({x}, {y}, 0, 0, $b.Size); \
         $b.Save('{file}', [System.Drawing.Imaging.ImageFormat]::Png)",
        w = area.width,
        h = area.height,
        x = area.x,
        y = area.y,
        file = file.display(),
    );
    let status = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .status()
        .expect("powershell");
    assert!(status.success() && file.is_file(), "no picture");
}

#[test]
#[ignore = "uses the real desktop"]
fn aot02_pictures_of_a_pinned_window() {
    let Some(desk) = Desk::acquire("AOT-02-pictures") else {
        return;
    };
    fs::create_dir_all(evidence_dir()).expect("evidence folder");
    // a window of our own behind, so that nothing else can be in the picture
    let behind = Target::open((150, 150));
    place(behind.handle, 150, 150, 900, 620);
    let pinned = Target::open((280, 260));
    pinned.window.set_text("Pinned test window");
    for theme in ["light", "dark"] {
        let app = App::launch("AOT-02-pictures", &settings(&[], theme));
        front(&behind.window);
        pin(&desk, &app, &pinned);
        // the notice has to be gone or out of the way
        let_pass(Duration::from_secs(4));
        let border = border_of(&app, pinned.handle).expect("border");
        let outer = probe::rect(border);
        let area = Rect {
            x: outer.x - 16,
            y: outer.y - 16,
            width: outer.width + 32,
            height: outer.height + 32,
        };
        for x in [area.x, area.x + area.width - 1] {
            for y in [area.y, area.y + area.height - 1] {
                let at = tt_win::window_style::Point { x, y };
                assert_eq!(probe::window_at(at), behind.handle, "not only our windows");
            }
        }
        let file = evidence_dir().join(format!("pinned-{theme}.png"));
        let _ = fs::remove_file(&file);
        capture(area, &file);
        hotkey(&desk, &pinned);
        wait_free(&app, &[&pinned]);
    }
}
