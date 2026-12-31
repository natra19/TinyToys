//! Screenshots of the Performance window and its settings page from the real app, light and
//! dark, at the default and at the minimum size. The list is filtered to the fake process
//! before it is shot, and the Performance tab is cut to the right of its device list, so that
//! no process, disk or network names of this PC reach the evidence.

use std::fs;
use std::path::Path;

use e2e::{App, Desk, Window, evidence_dir, wait_until};
use tt_win::test_support::screenshot;
use tt_win::window_style::window_rect;

use crate::common::go_to;
use crate::converter_gallery::{shoot, shrink};
use crate::converter_support::CTRL;
use crate::performance_support::*;

/// The whole picture only ever exists in a temporary folder.
#[track_caller]
fn shoot_without_devices(window: &Window, name: &str) {
    crate::advanced_copy::let_pass(std::time::Duration::from_millis(500));
    let start = std::time::Instant::now();
    // the tree can lag behind a resize: nothing is shot until the rail is inside the window,
    // as a cut in the wrong place would leave device names in the picture
    let cut = loop {
        let list = window.element("perf-devices").bounds();
        let frame = window_rect(window.handle()).expect("window rect");
        let right = list.filter(|l| l.2 > 0).map(|l| l.0 + l.2 - frame.x);
        if let Some(cut) = right.and_then(|right| u32::try_from(right).ok()) {
            break cut;
        }
        assert!(
            start.elapsed() < e2e::TIMEOUT,
            "the rail is at {list:?}, the window at {frame:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    let folder = tempfile::tempdir().expect("temporary folder");
    let whole = folder.path().join("whole.png");
    screenshot(window.handle(), &whole).expect("screenshot");
    fs::create_dir_all(evidence_dir()).expect("evidence folder");
    crop_left(&whole, &evidence_dir().join(format!("{name}.png")), cut);
}

fn crop_left(from: &Path, to: &Path, cut: u32) {
    let file = std::io::BufReader::new(fs::File::open(from).expect("picture"));
    let mut reader = png::Decoder::new(file).read_info().expect("png");
    let mut pixels = vec![0; reader.output_buffer_size().expect("size")];
    let info = reader.next_frame(&mut pixels).expect("pixels");
    assert!(cut < info.width, "nothing is left of the picture");
    let each = info.color_type.samples();
    let kept: Vec<u8> = pixels
        .chunks_exact(info.line_size)
        .take(info.height as usize)
        .flat_map(|line| &line[cut as usize * each..info.width as usize * each])
        .copied()
        .collect();
    let file = fs::File::create(to).expect("file");
    let mut encoder = png::Encoder::new(file, info.width - cut, info.height);
    encoder.set_color(info.color_type);
    encoder.set_depth(info.bit_depth);
    let mut writer = encoder.write_header().expect("header");
    writer.write_image_data(&kept).expect("pixels");
}

#[test]
#[ignore = "uses the real desktop"]
fn pm_gallery() {
    let Some(desk) = Desk::acquire("PM-gallery") else {
        return;
    };
    for theme in ["light", "dark"] {
        let text = settings() + &format!("\n[general]\ntheme = \"{theme}\"\n");
        let app = App::launch("PM-gallery", &text).without_screenshots();
        let fakes = Fakes::new();
        let Some(window) = open_from_tray(&desk, &app) else {
            return;
        };
        let fake = fakes.start("", 0);
        filter(&desk, &window, &fakes.prefix);
        wait_row(&window, fake.identity);
        let only_fake = || {
            let rows = window.elements_with_prefix("proc-row-");
            rows.len() == 1 && window.elements_with_prefix("proc-group-").is_empty()
        };
        wait_until("only the fake process in the list", only_fake);
        shoot(&window, &format!("performance-processes-{theme}"));

        window.click(&desk, "perf-tab-performance");
        window.element("perf-value-clock");
        shoot_without_devices(&window, &format!("performance-cpu-{theme}"));
        shrink(&window);
        shoot_without_devices(&window, &format!("performance-cpu-{theme}-min"));
        window.click(&desk, "perf-tab-processes");
        wait_until("only the fake process in the list", only_fake);
        shoot(&window, &format!("performance-processes-{theme}-min"));
        window.press(&desk, CTRL, KEY_W);
        wait_closed(&app);

        let page = app.open_settings();
        page.activate(&desk);
        go_to(&desk, &page, "nav-performance", "open-performance");
        shoot(&page, &format!("performance-page-{theme}"));
        shrink(&page);
        shoot(&page, &format!("performance-page-{theme}-min"));
    }
}
