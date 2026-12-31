//! Times and sizes on generated screen content. Run alone, in release.

use std::time::Instant;

use super::*;

/// A window with text-like strokes, a gradient and a photograph, at `width` x `height`; `step`
/// moves a cursor, types, and from 200 on scrolls the text.
fn screen(width: u32, height: u32, step: u32) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let mut data = vec![243u8; w * h * 4];
    let mut set = |x: usize, y: usize, [r, g, b]: [u8; 3]| {
        if x < w && y < h {
            data[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&[b, g, r, 255]);
        }
    };
    for y in 0..h {
        for x in 0..w {
            if y < h / 14 {
                set(x, y, [0, 95, 184]);
            } else if x > w * 3 / 5 && y > h / 2 {
                let noise = ((x * 7919 + y * 6271) % 13) as u8;
                set(
                    x,
                    y,
                    [(x % 251) as u8 / 2 + noise, (y % 241) as u8, 180 - noise],
                );
            }
        }
    }
    let scrolled = step.saturating_sub(200) as usize * 6;
    for i in 0..(w * h / 90) {
        let (x, y) = (i * 37 % (w / 2), h / 10 + (i * 53 + scrolled) % (h * 4 / 5));
        let shade = [30, 110, 180][i % 3];
        for dy in 0..3 {
            set(x + dy % 2, y + dy, [shade; 3]);
        }
    }
    let typed = (step % 120) as usize;
    for i in 0..typed * 12 {
        set(20 + i % 400, h - 30 + i * 7 % 12, [20; 3]);
    }
    let cursor = (step as usize * 9 % w, h / 3 + step as usize * 3 % (h / 3));
    for dy in 0..18 {
        for dx in 0..=dy / 2 {
            set(cursor.0 + dx, cursor.1 + dy, [0; 3]);
        }
    }
    data
}

#[test]
#[ignore = "a measurement: run alone, in release, with --ignored --nocapture"]
fn gif_time_and_size() {
    for (from, frames) in [((960, 540), 450u32), ((1920, 1080), 450)] {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(".tinytoys-gif-m.frames");
        let mut sink = GifSink::create(&path, from).unwrap();
        let step = Duration::from_micros(1_000_000 / 15);
        let mut spent = Duration::ZERO;
        for i in 0..frames {
            let data = screen(from.0, from.1, i);
            let start = Instant::now();
            sink.picture(&data, step * i, step, false).unwrap();
            spent += start.elapsed();
        }
        sink.finish().unwrap();
        let temp = std::fs::metadata(&path).unwrap().len();
        let start = Instant::now();
        let gif = encode_to(GifFrames::new(path), folder.path());
        let encoding = start.elapsed();
        println!(
            "{from:?}, {frames} pictures: {:.1} ms a picture while recording, temp {:.1} MB, \
             encode {:.1} s, gif {:.1} MB",
            spent.as_secs_f64() * 1000.0 / f64::from(frames),
            temp as f64 / 1e6,
            encoding.as_secs_f64(),
            std::fs::metadata(gif).unwrap().len() as f64 / 1e6,
        );
    }
}

fn encode_to(frames: GifFrames, folder: &Path) -> PathBuf {
    let part = part_path(folder, "m.gif").unwrap();
    frames
        .encode(&part, "m.gif", &AtomicBool::new(false), |_| {})
        .unwrap()
}
