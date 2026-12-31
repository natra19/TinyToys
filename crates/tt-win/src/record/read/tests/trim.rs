use super::*;

fn request<'a>(source: &'a Path, part: &'a Path, start: u64, end: u64) -> TrimRequest<'a> {
    TrimRequest {
        source,
        part,
        name: "Recording a (trimmed).mp4",
        start: ms(start),
        end: ms(end),
    }
}

/// The sound of a file, in frames per channel as decoded.
fn sound_length(path: &Path) -> Duration {
    crate::record::video::tests::read::read(path).sound_length()
}

#[test]
fn a_cut_starts_at_a_key_frame_keeps_the_pictures_and_the_original() {
    let _limit = time_limit(60);
    let folder = tempfile::tempdir().unwrap();
    let source = recording(folder.path(), true);
    let before = std::fs::read(&source).unwrap();
    let part = part_path(folder.path(), "Recording a (trimmed).mp4").unwrap();
    let mut seen = Vec::new();
    let done = trim(&request(&source, &part, 1500, 2350), &go(), |p| {
        seen.push(p)
    })
    .unwrap();
    assert_eq!(done.path.file_name().unwrap(), "Recording a (trimmed).mp4");
    assert!(done.start.abs_diff(ms(1000)) <= ms(1), "{done:?}");
    assert!(done.end.abs_diff(ms(2350)) <= ms(2), "{done:?}");
    assert_eq!(done.bytes, std::fs::metadata(&done.path).unwrap().len());
    assert!(!part.exists());
    assert!(seen.is_sorted() && seen.last() == Some(&1.0), "{seen:?}");
    assert_eq!(std::fs::read(&source).unwrap(), before);

    let mut preview = Preview::open(&done.path, &temp(), (320, 320), &go()).unwrap();
    let info = preview.info().clone();
    // 1.0 to 2.3 s, the last picture cut at 2.35 s
    assert_eq!(info.frames, 14);
    assert!(info.duration.abs_diff(ms(1350)) <= ms(10), "{info:?}");
    assert_eq!(info.key_frames[0], Duration::ZERO);
    assert!(info.sound);
    while let Some(picture) = preview.next(&go()).unwrap() {
        near(middle(&picture), colour_at(picture.time + ms(1001)));
    }
    // sound and picture stay together: AAC comes in packets of 21 ms
    let sound = sound_length(&done.path);
    assert!(sound.abs_diff(ms(1350)) <= ms(70), "{sound:?}");
}

#[test]
fn a_whole_copy_and_a_copy_of_a_copy_work() {
    let _limit = time_limit(60);
    let folder = tempfile::tempdir().unwrap();
    let source = recording(folder.path(), false);
    let part = folder.path().join("a.part");
    let whole = trim(&request(&source, &part, 0, 60_000), &go(), |_| {}).unwrap();
    assert!(whole.end.abs_diff(ms(3000)) <= ms(2), "{whole:?}");
    let again = trim(&request(&whole.path, &part, 2100, 2500), &go(), |_| {}).unwrap();
    // the taken name is not overwritten
    assert_eq!(
        again.path.file_name().unwrap(),
        "Recording a (trimmed) (2).mp4"
    );
    assert!(again.start.abs_diff(ms(2000)) <= ms(1), "{again:?}");
    let mut preview = Preview::open(&again.path, &temp(), (320, 320), &go()).unwrap();
    near(
        middle(&preview.at(ms(0), &go()).unwrap()),
        colour_at(ms(2000)),
    );
}

#[test]
fn refusals_cancel_and_a_full_disk_leave_no_file() {
    let _limit = time_limit(60);
    let folder = tempfile::tempdir().unwrap();
    let source = recording(folder.path(), true);
    let part = folder.path().join("a.part");
    for (start, end) in [(1000, 1000), (2000, 1000), (3000, 4000), (9000, 9500)] {
        let result = trim(&request(&source, &part, start, end), &go(), |_| {});
        assert!(matches!(result, Err(ReadError::EmptyRange)), "{result:?}");
    }
    let cancel = go();
    let result = trim(&request(&source, &part, 0, 3000), &cancel, |_| {
        cancel.store(true, SeqCst);
    });
    assert!(matches!(result, Err(ReadError::Cancelled)), "{result:?}");
    for writes in [0, 5, 40] {
        let result = super::super::trim::run(
            &request(&source, &part, 0, 3000),
            &go(),
            &mut |_| {},
            Some(writes),
        );
        assert!(matches!(result, Err(ReadError::DiskFull)), "{result:?}");
        assert!(!part.exists());
    }
    // somebody else's part file is left alone
    std::fs::write(&part, "mine").unwrap();
    assert!(trim(&request(&source, &part, 0, 3000), &go(), |_| {}).is_err());
    assert_eq!(std::fs::read_to_string(&part).unwrap(), "mine");
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 2);
}

#[test]
fn a_cut_after_the_sound_ended_has_no_sound_track_and_opens() {
    let _limit = time_limit(60);
    let folder = tempfile::tempdir().unwrap();
    // one second of sound, three of pictures
    let source = recording_with(folder.path(), 10);
    let part = folder.path().join("a.part");
    let late = trim(&request(&source, &part, 2000, 3000), &go(), |_| {}).unwrap();
    assert!(!late.tracks_left_out);
    let mut preview = Preview::open(&late.path, &temp(), (320, 320), &go()).unwrap();
    assert!(!preview.info().sound);
    near(
        middle(&preview.at(ms(0), &go()).unwrap()),
        colour_at(ms(2000)),
    );
    let early = trim(&request(&source, &part, 0, 2000), &go(), |_| {}).unwrap();
    let preview = Preview::open(&early.path, &temp(), (320, 320), &go()).unwrap();
    assert!(preview.info().sound);
}
