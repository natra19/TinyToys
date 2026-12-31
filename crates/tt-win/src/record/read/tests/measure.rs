//! Times of opening, seeking and cutting a longer file. Run alone, in release.

use std::time::Instant;

use super::*;

#[test]
#[ignore = "a measurement: run alone, in release, with --ignored --nocapture"]
fn reading_and_cutting_a_minute() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("long.mp4");
    {
        let _runtime = Runtime::start().unwrap();
        let format = Format {
            width: 1280,
            height: 720,
            bit_rate: 4_000_000,
            sound: true,
            ..FORMAT
        };
        let mut writer = Mp4Writer::open(&path, &format, false).unwrap();
        for i in 0..1800u64 {
            let time = Duration::from_micros(i * 1_000_000 / 30);
            let mut picture = nv12(1280, 720, yuv(220, (i % 250) as u8, 40));
            for (at, value) in picture.iter_mut().take(1280 * 200).enumerate() {
                *value = ((at * 31 + i as usize * 7) % 219) as u8 + 16;
            }
            writer
                .picture(&picture, time, Duration::from_micros(33_333), i % 30 == 0)
                .unwrap();
            while writer.backlog() > 2 {
                thread::sleep(ms(1));
            }
            writer.sound(&[500; 3200], time).unwrap();
        }
        writer.finish().unwrap();
    }
    let start = Instant::now();
    let mut preview = Preview::open(&path, &temp(), (760, 500), &go()).unwrap();
    let info = preview.info();
    println!(
        "{:.1} MB, {} frames, {} key frames: open {:?}",
        info.bytes as f64 / 1e6,
        info.frames,
        info.key_frames.len(),
        start.elapsed()
    );
    for at in [0, 30_500, 59_900, 10_900] {
        let start = Instant::now();
        preview.at(ms(at), &go()).unwrap();
        println!("seek to {at} ms: {:?}", start.elapsed());
    }
    let start = Instant::now();
    for _ in 0..300 {
        preview.next(&go()).unwrap();
    }
    println!("300 pictures played: {:?}", start.elapsed());
    let part = folder.path().join("a.part");
    let request = TrimRequest {
        source: &path,
        part: &part,
        name: "cut.mp4",
        start: ms(5_000),
        end: ms(55_000),
    };
    let start = Instant::now();
    let cut = trim(&request, &go(), |_| {}).unwrap();
    println!(
        "cut of 50 s, {:.1} MB: {:?}",
        cut.bytes as f64 / 1e6,
        start.elapsed()
    );
}
