//! Time per frame and peak memory at full size. Prints; asserts nothing about the clock.
//! Run one test at a time: the peak is that of the process.

use std::time::Instant;

use super::super::{Reading, Step, Stitcher};
use super::page::{Sheet, manual};
use crate::capture::picture::Picture;

const LINE: usize = 20;

/// A frame of a page that goes on for ever, made as it is asked for: no page is held.
fn view(width: usize, height: usize, offset: usize) -> Picture {
    let mut bgra = Vec::with_capacity(width * height * 4);
    let mut line = Sheet::white(width, LINE);
    let mut drawn = None;
    for row in offset..offset + height {
        if drawn != Some(row / LINE) {
            drawn = Some(row / LINE);
            line = Sheet::white(width, LINE);
            line.words(100..width - 400, 0, (row / LINE) as u64 + 3);
        }
        bgra.extend(line.row(row % LINE).iter().flat_map(|&v| [v, v, v, 255]));
    }
    Picture::new(width as u32, height as u32, bgra).expect("sized")
}

/// Peak working set of this process in MB, as Windows counts it.
fn peak_mb() -> String {
    let script = format!(
        "[int]((Get-Process -Id {}).PeakWorkingSet64 / 1e6)",
        std::process::id()
    );
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .expect("powershell");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn to_the_limit(width: usize, height: usize) {
    let mut stitcher =
        Stitcher::new(view(width, height, 0), Reading::default(), manual()).expect("tall enough");
    let mut times = Vec::new();
    let mut offset = 0;
    loop {
        offset += 250;
        let frame = view(width, height, offset);
        let start = Instant::now();
        let step = stitcher.push(frame, Reading::default());
        times.push(start.elapsed().as_secs_f64() * 1000.0);
        match step {
            Step::Appended { .. } => {}
            Step::Full => break,
            other => panic!("{other:?} at {offset}"),
        }
    }
    let joining = peak_mb();
    let start = Instant::now();
    let stitched = stitcher.finish().expect("enough memory");
    let finish = start.elapsed().as_secs_f64() * 1000.0;
    times.sort_by(f64::total_cmp);
    println!(
        "{width}x{height}: frames={} median_ms={:.1} max_ms={:.1} finish_ms={finish:.0} height={} picture_mb={} peak_mb_joining={joining} peak_mb={}",
        times.len(),
        times[times.len() / 2],
        times[times.len() - 1],
        stitched.picture.height(),
        stitched.picture.bgra().len() / 1_000_000,
        peak_mb(),
    );
}

#[test]
#[ignore = "timing and memory; run alone, in release with --nocapture"]
fn full_hd_frames_up_to_the_longest_picture() {
    to_the_limit(1920, 1080);
}

#[test]
#[ignore = "timing and memory; run alone, in release with --nocapture"]
fn four_k_frames_up_to_the_longest_picture() {
    to_the_limit(3840, 2160);
}
