use super::*;

#[test]
fn a_recording_is_described_and_shown_at_any_time() {
    let _limit = time_limit(60);
    let folder = tempfile::tempdir().unwrap();
    let path = recording(folder.path(), true);
    let mut preview = Preview::open(&path, &temp(), (4000, 4000), &go()).unwrap();
    let info = preview.info().clone();
    assert_eq!((info.width, info.height), (320, 192));
    assert_eq!((info.frames, info.sound), (30, true));
    assert!(info.duration.abs_diff(ms(3000)) <= ms(2), "{info:?}");
    assert_eq!(info.bytes, std::fs::metadata(&path).unwrap().len());
    let keys: Vec<_> = info.key_frames.iter().map(|k| k.as_millis()).collect();
    assert_eq!(keys, [0, 1000, 2000]);
    // forwards, back over a key frame, within one, past the end
    for at in [0, 1700, 2900, 600, 750, 9999] {
        let picture = preview.at(ms(at), &go()).unwrap();
        let wanted = ms(at.min(2900) / 100 * 100);
        assert!(picture.time.abs_diff(wanted) <= ms(1), "{picture:?} {at}");
        assert_eq!((picture.width, picture.height), (320, 192));
        assert_eq!(picture.rgba.len(), 320 * 192 * 4);
        near(middle(&picture), colour_at(wanted));
    }
}

#[test]
fn frames_are_stepped_and_played_in_order() {
    let _limit = time_limit(60);
    let folder = tempfile::tempdir().unwrap();
    let path = recording(folder.path(), false);
    let mut preview = Preview::open(&path, &temp(), (160, 160), &go()).unwrap();
    let mut times = Vec::new();
    while let Some(picture) = preview.next(&go()).unwrap() {
        assert_eq!((picture.width, picture.height), (160, 96));
        near(middle(&picture), colour_at(picture.time + ms(1)));
        times.push((picture.time.as_millis() as u64 + 1) / 100);
    }
    assert_eq!(times, (0..30).collect::<Vec<_>>());
    for i in (19..29).rev() {
        let picture = preview.previous(&go()).unwrap().unwrap();
        assert!(picture.time.abs_diff(ms(i * 100)) <= ms(1), "{picture:?}");
    }
    preview.at(ms(0), &go()).unwrap();
    assert!(preview.previous(&go()).unwrap().is_none());
    let second = preview.next(&go()).unwrap().unwrap();
    assert!(second.time.abs_diff(ms(100)) <= ms(1));
}

#[test]
fn a_cancel_stops_and_the_next_picture_is_still_right() {
    let _limit = time_limit(60);
    let folder = tempfile::tempdir().unwrap();
    let path = recording(folder.path(), false);
    let cancel = AtomicBool::new(true);
    assert!(matches!(
        Preview::open(&path, &temp(), (320, 320), &cancel),
        Err(ReadError::Cancelled)
    ));
    let mut preview = Preview::open(&path, &temp(), (320, 320), &go()).unwrap();
    preview.at(ms(1200), &go()).unwrap();
    assert!(matches!(
        preview.at(ms(2500), &cancel),
        Err(ReadError::Cancelled)
    ));
    near(
        middle(&preview.at(ms(1300), &go()).unwrap()),
        colour_at(ms(1300)),
    );
}

/// Eight seconds in which every picture has its own brightness.
fn numbered(folder: &Path) -> PathBuf {
    let path = folder.join("numbered.mp4");
    let _runtime = Runtime::start().unwrap();
    let mut writer = Mp4Writer::open(&path, &FORMAT, false).unwrap();
    for i in 0..240u64 {
        let picture = nv12(FORMAT.width, FORMAT.height, (shade(i), 128, 128));
        let time = Duration::from_micros(i * 1_000_000 / 30);
        writer
            .picture(&picture, time, Duration::from_micros(33_333), i % 30 == 0)
            .unwrap();
        while writer.backlog() > 1 {
            thread::sleep(ms(1));
        }
    }
    writer.finish().unwrap();
    path
}

fn shade(i: u64) -> u8 {
    (i * 37 % 200) as u8 + 25
}

#[test]
fn a_jump_in_a_recording_shows_the_picture_of_that_time() {
    let _limit = time_limit(90);
    let folder = tempfile::tempdir().unwrap();
    let path = numbered(folder.path());
    assert!(super::super::source::fragmented(&path).unwrap());
    let temp = folder.path().join("temp");
    let mut preview = Preview::open(&path, &temp, (64, 64), &go()).unwrap();
    assert_eq!(std::fs::read_dir(&temp).unwrap().count(), 1);
    let straight: Vec<Picture> = std::iter::from_fn(|| preview.next(&go()).unwrap()).collect();
    assert_eq!(straight.len(), 240);
    for i in [200, 31, 239, 119, 121, 7, 180, 61, 0, 150] {
        let at = Duration::from_micros(i as u64 * 1_000_000 / 30 + 1_000);
        assert_eq!(preview.at(at, &go()).unwrap(), straight[i], "picture {i}");
    }
    drop(preview);
    assert_eq!(std::fs::read_dir(&temp).unwrap().count(), 0);
}
