use std::time::Duration;

use super::clicks::{Clicks, MAX_RINGS, SHOWN};
use super::colour::yuv;
use super::fragments::{video_run, video_timescale};
use super::grid::Grid;
use super::plan::{Sizes, bit_rate, sizes};
use super::plan::{backlog_limit, frame_rate, level};
use super::queue::{Item, MAX_WAITING_PICTURES, Queue};
use super::recovery::{Scan, part_name, recovered_name, scan};
use super::stop::{
    Limits, MIN_FREE, MIN_FREE_TO_START, StopReason, can_start, check, write_failure,
};
use super::timeline::{Emit, Pacer, STILL_REPEAT, Timeline};

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

#[test]
fn sides_are_even_at_least_64_and_fit_the_encoder() {
    let plain = |w, h| sizes(w, h).map(|s| (s.crop, s.video));
    assert_eq!(plain(323, 195), Some(((322, 194), (322, 194))));
    assert_eq!(plain(65, 65), Some(((64, 64), (64, 64))));
    assert_eq!(plain(63, 500), None);
    assert_eq!(
        sizes(5120, 2880),
        Some(Sizes {
            crop: (5120, 2880),
            video: (4096, 2304)
        })
    );
    assert_eq!(plain(2160, 3840), Some(((2160, 3840), (1296, 2304))));
    assert_eq!(plain(12000, 100).map(|(_, video)| video), Some((4096, 64)));
}

#[test]
fn bit_rate_follows_size_and_rate_up_to_40_mbit() {
    assert_eq!(bit_rate((1920, 1080), 30), 8_000_000);
    assert_eq!(bit_rate((1920, 1080), 60), 12_000_000);
    assert_eq!(bit_rate((4096, 2304), 60), 40_000_000);
    assert_eq!(bit_rate((64, 64), 30), 500_000);
}

#[test]
fn pauses_are_removed_from_media_time() {
    let mut line = Timeline::new(ms(1000));
    assert_eq!(line.stamp(ms(999)), None);
    line.pause(ms(2000));
    assert_eq!(line.stamp(ms(2500)), None);
    assert_eq!(line.elapsed(ms(9000)), ms(1000));
    line.resume(ms(5000));
    assert_eq!(line.stamp(ms(1500)), Some(ms(500)));
    // delivered late, captured inside the pause
    assert_eq!(line.stamp(ms(3000)), None);
    assert_eq!(line.stamp(ms(5200)), Some(ms(1200)));
    assert_eq!(line.elapsed(ms(6000)), ms(2000));
}

#[test]
fn a_sound_block_is_cut_at_the_start_and_at_a_pause() {
    let mut line = Timeline::new(ms(1000));
    assert_eq!(line.clip(ms(995), 480, 48_000), Some((240, 240, ms(0))));
    line.pause(ms(2000));
    assert_eq!(line.clip(ms(1995), 480, 48_000), Some((0, 240, ms(995))));
    assert_eq!(line.clip(ms(2000), 480, 48_000), None);
}

#[test]
fn frames_are_paced_to_the_ceiling() {
    let mut pacer = Pacer::new(30);
    let mut written = 0;
    // a 144 Hz source for two seconds
    for i in 0..288u64 {
        let now = Duration::from_micros(i * 6944);
        if pacer.decide(now, true) == Emit::Fresh {
            pacer.wrote(now);
            written += 1;
        }
    }
    assert!((58..=62).contains(&written), "{written}");
}

#[test]
fn a_still_screen_is_repeated_and_times_only_go_forward() {
    let mut pacer = Pacer::new(30);
    assert_eq!(pacer.decide(ms(5000), false), Emit::Nothing);
    assert_eq!(pacer.wrote(ms(100)), ms(100));
    assert_eq!(pacer.decide(ms(599), false), Emit::Nothing);
    assert_eq!(pacer.decide(ms(100) + STILL_REPEAT, false), Emit::Repeat);
    assert_eq!(pacer.wrote(ms(90)), ms(101));
}

#[test]
fn a_full_queue_drops_pictures_and_keeps_sound() {
    let mut queue: Queue<u32, u32> = Queue::default();
    for i in 0..MAX_WAITING_PICTURES as u32 {
        assert!(queue.push(Item::Picture(i)).is_ok());
    }
    assert!(queue.push(Item::Picture(9)).is_err());
    assert!(queue.push(Item::Sound(1)).is_ok());
    assert_eq!(queue.pop(), Some(Item::Picture(0)));
    assert!(queue.push(Item::Picture(9)).is_ok());
}

#[test]
fn disk_time_and_size_end_a_recording() {
    let limits = Limits {
        duration: Some(ms(30_000)),
        bytes: Some(1000),
    };
    assert!(!can_start(MIN_FREE_TO_START - 1) && can_start(MIN_FREE_TO_START));
    assert_eq!(check(limits, ms(1), 1, Some(MIN_FREE)), None);
    assert_eq!(
        check(limits, ms(1), 1, Some(MIN_FREE - 1)),
        Some(StopReason::DiskFull)
    );
    assert_eq!(
        check(limits, ms(30_000), 1, None),
        Some(StopReason::TimeLimit)
    );
    assert_eq!(
        check(limits, ms(1), 1000, None),
        Some(StopReason::SizeLimit)
    );
    assert_eq!(write_failure(0x8007_0070_u32 as i32), StopReason::DiskFull);
    assert_eq!(
        write_failure(0x8007_00DF_u32 as i32),
        StopReason::FileTooLarge
    );
    assert_eq!(write_failure(-1), StopReason::Failed);
}

fn boxes(list: &[(&str, usize)]) -> Vec<u8> {
    let mut file = Vec::new();
    for &(name, size) in list {
        file.extend_from_slice(&(size as u32).to_be_bytes());
        file.extend_from_slice(name.as_bytes());
        file.resize(file.len() + size - 8, 0);
    }
    file
}

fn read_from(file: &[u8]) -> impl FnMut(u64, &mut [u8]) -> Result<(), ()> {
    |at, into| {
        let at = at as usize;
        let from = file.get(at..at + into.len()).ok_or(())?;
        into.copy_from_slice(from);
        Ok(())
    }
}

fn examine(file: &[u8]) -> Scan {
    scan(file.len() as u64, read_from(file)).unwrap()
}

#[test]
fn a_cut_file_keeps_its_complete_fragments_and_unclear_files_are_told_apart() {
    let file = boxes(&[
        ("ftyp", 16),
        ("moov", 40),
        ("moof", 24),
        ("mdat", 100),
        ("moof", 24),
        ("mdat", 100),
    ]);
    assert_eq!(examine(&file), Scan::Playable(304));
    assert_eq!(examine(&file[..303]), Scan::Playable(180));
    // the first fragment is cut: there is data, but nothing that plays
    assert_eq!(examine(&file[..179]), Scan::Unclear);
    // header only
    assert_eq!(examine(&file[..80]), Scan::Empty);
    assert_eq!(examine(&file[..30]), Scan::Empty);
    assert_eq!(examine(&[]), Scan::Empty);
    assert_eq!(
        examine(&boxes(&[("ftyp", 16), ("mdat", 100)])),
        Scan::Unclear
    );
    assert_eq!(examine(&[0; 64]), Scan::Unclear);
    assert_eq!(examine(&[7; 64]), Scan::Unclear);
    // garbage after good fragments is not an unfinished box
    let mut damaged = file.clone();
    damaged.extend([0; 32]);
    assert_eq!(examine(&damaged), Scan::Unclear);
}

#[test]
fn a_read_that_fails_is_an_error_and_not_the_end_of_the_file() {
    let file = boxes(&[("ftyp", 16), ("moov", 40), ("moof", 24), ("mdat", 100)]);
    for fails_at in [0, 16, 56, 80] {
        let mut read = read_from(&file);
        let found = scan(file.len() as u64, |at, into| {
            if at >= fails_at {
                Err(())
            } else {
                read(at, into)
            }
        });
        assert_eq!(found, Err(()));
    }
}

#[test]
fn part_and_recovered_names() {
    assert_eq!(part_name("Recording a.mp4"), "Recording a.mp4.part");
    assert_eq!(
        recovered_name("Recording a.mp4.part"),
        "Recording a (recovered).mp4"
    );
}

#[test]
fn clicks_are_shown_shortly() {
    let mut clicks = Clicks::default();
    for i in 0..=MAX_RINGS as i32 {
        clicks.add(i, 0, ms(100));
    }
    assert_eq!(clicks.shown(ms(200)).first(), Some(&(1, 0)));
    assert!(clicks.shown(ms(100) + SHOWN).is_empty());
}

#[test]
fn colours_are_bt709_studio_range() {
    assert_eq!(yuv(0, 0, 0), (16, 128, 128));
    assert_eq!(yuv(255, 255, 255), (235, 128, 128));
    assert_eq!(yuv(255, 0, 0), (63, 102, 240));
    assert_eq!(yuv(0, 0, 255), (32, 240, 118));
}

#[test]
fn the_rate_is_lowered_only_when_no_level_takes_the_size() {
    assert_eq!(level((1920, 1080), 30), Some(40));
    assert_eq!(level((1920, 1080), 60), Some(42));
    assert_eq!(level((3840, 2160), 60), Some(52));
    assert_eq!(level((4096, 2304), 30), Some(52));
    assert_eq!(level((4096, 2048), 30), Some(51));
    assert_eq!(level((4096, 2304), 60), None);
    assert_eq!(frame_rate((4096, 2304), 60), 30);
    assert_eq!(frame_rate((3840, 2160), 60), 60);
}

#[test]
fn the_backlog_is_bounded_in_bytes() {
    assert_eq!(backlog_limit(1920 * 1080 * 3 / 2), 60);
    assert_eq!(backlog_limit(4096 * 2304 * 3 / 2), 18);
    assert_eq!(backlog_limit(usize::MAX), 8);
}

#[test]
fn a_grid_repeats_a_picture_slot_by_slot_and_repays_what_the_file_lost() {
    let mut grid = Grid::new(30);
    assert_eq!(grid.fill(ms(100)), [(0, 1), (1, 1), (2, 1)]);
    // falling behind: nothing done for two seconds, then 8 samples a second
    let mut grid = Grid::new(30);
    grid.fill(ms(1000));
    grid.adapt(29, 20);
    grid.fill(ms(2000));
    // 30 more samples given at the old stride would be 60; 8 of them done since the last look
    let behind = 30 + grid.fill(ms(2000)).len() as u64;
    grid.adapt(behind.max(21), 20);
    let samples = grid.fill(ms(4000));
    let stride = samples[0].1;
    assert!(
        stride > 1 && samples.iter().all(|&(_, len)| len == stride),
        "{samples:?}"
    );
    // the end takes what was left over, and closes with one slot
    let closing = grid.closing();
    let end = closing.last().map(|&(at, len)| (at + u64::from(len), len));
    // at most one slot past the end
    assert!(matches!(end, Some((120 | 121, 1))), "{closing:?}");
    // the file kept only one slot of the first run of three samples
    grid = Grid::new(30);
    grid.fill(ms(100));
    grid.stored(3, 1);
    assert_eq!(grid.fill(ms(100)), [(3, 1), (4, 1)]);
}

fn child(name: &str, body: &[u8]) -> Vec<u8> {
    let mut data = (body.len() as u32 + 8).to_be_bytes().to_vec();
    data.extend(name.as_bytes());
    data.extend(body);
    data
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

#[test]
fn the_video_runs_of_a_fragment_are_read() {
    let mdhd = child("mdhd", &words(&[0, 0, 0, 30_000, 0]));
    let trak = child("trak", &child("mdia", &mdhd));
    assert_eq!(video_timescale(&trak), Some(30_000));
    // flags: data offset, duration, size
    let trun = child("trun", &words(&[0x301, 2, 0, 3000, 10, 1000, 10]));
    let video = [child("tfhd", &words(&[0, 1])), trun].concat();
    let sound = child("tfhd", &words(&[0, 2]));
    let moof = [child("traf", &sound), child("traf", &video)].concat();
    assert_eq!(video_run(&moof), Some((2, 4000)));
    assert_eq!(video_run(&child("traf", &sound)), None);
}
