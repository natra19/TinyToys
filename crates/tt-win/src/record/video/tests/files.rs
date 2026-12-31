//! SR-03 and recovery: a writer that is killed, and a file that is cut off.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use super::read::read;
use super::writer::{FORMAT, nv12};
use crate::record::video::mf::Runtime;
use crate::record::video::muxer::Sink;
use crate::record::video::writer::Mp4Writer;
use crate::record::video::{Recovery, recover};

const CHILD: &str = "TT_RECORD_KILL_FOLDER";
const SECONDS: u64 = 8;

/// Writes `SECONDS` of video at 30 fps, without closing the file.
fn write(mut writer: Mp4Writer) -> Mp4Writer {
    let step = Duration::from_nanos(1_000_000_000 / 30);
    for i in 0..SECONDS as u32 * 30 {
        let shade = (i % 200) as u8 + 20;
        let picture = nv12(FORMAT.width, FORMAT.height, (shade, 128, 128));
        writer
            .picture(&picture, step * i, step, i % 30 == 0)
            .unwrap();
        // As fast as this the encoder would seem to fall behind, and pictures be left out.
        let limit = Instant::now() + Duration::from_millis(100);
        while writer.backlog() > 10 && Instant::now() < limit {
            thread::sleep(Duration::from_millis(1));
        }
    }
    // The encoder may keep some pictures until more come: wait until it stops, not for none.
    let limit = Instant::now() + Duration::from_secs(5);
    let (mut behind, mut since) = (writer.backlog(), Instant::now());
    while since.elapsed() < Duration::from_millis(300) && Instant::now() < limit {
        thread::sleep(Duration::from_millis(20));
        if writer.backlog() != behind {
            (behind, since) = (writer.backlog(), Instant::now());
        }
    }
    println!("pictures the encoder keeps: {behind}");
    writer
}

/// Does nothing unless [`a_killed_writer_leaves_a_file_that_can_be_saved`] started it.
#[test]
fn child_that_writes_until_killed() {
    let _limit = super::time_limit(40);
    let Some(folder) = std::env::var_os(CHILD).map(PathBuf::from) else {
        return;
    };
    let _runtime = Runtime::start().unwrap();
    let path = folder.join("Recording x.mp4.part");
    let _writer = write(Mp4Writer::create(&path, &FORMAT).unwrap());
    thread::sleep(Duration::from_millis(500));
    std::fs::write(folder.join("ready"), b"").unwrap();
    // killed here; the limit only keeps a lost child from staying
    thread::sleep(Duration::from_secs(30));
}

/// SR-03
#[test]
fn a_killed_writer_leaves_a_file_that_can_be_saved() {
    let _limit = super::time_limit(40);
    let folder = tempfile::tempdir().unwrap();
    let name = "record::video::tests::files::child_that_writes_until_killed";
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([name, "--exact"])
        .env(CHILD, folder.path())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !folder.path().join("ready").exists() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
    let ready = folder.path().join("ready").exists();
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(ready);
    let part = folder.path().join("Recording x.mp4.part");
    let Recovery::Kept(path) = recover(&part).unwrap() else {
        panic!("nothing was kept");
    };
    assert_eq!(path.file_name().unwrap(), "Recording x (recovered).mp4");
    let video = read(&path);
    println!("killed writer: {:?} of {SECONDS} s recovered", video.end);
    assert!(
        video.end >= Duration::from_secs(SECONDS - 2),
        "{:?}",
        video.end
    );
}

#[test]
fn a_file_cut_in_the_middle_plays_up_to_there() {
    let _limit = super::time_limit(40);
    let folder = tempfile::tempdir().unwrap();
    let whole = folder.path().join("whole.mp4");
    {
        let _runtime = Runtime::start().unwrap();
        // The software encoder: a busy PC does not make it leave pictures out.
        write(Mp4Writer::open(&whole, &FORMAT, false).unwrap())
            .finish()
            .unwrap();
    }
    assert!(read(&whole).end >= Duration::from_secs(SECONDS - 1));
    let bytes = std::fs::read(&whole).unwrap();
    let part = folder.path().join("Recording y.mp4.part");
    std::fs::write(&part, &bytes[..bytes.len() * 6 / 10]).unwrap();
    let Recovery::Kept(path) = recover(&part).unwrap() else {
        panic!("nothing was kept");
    };
    let video = read(&path);
    println!("cut at 60 %: {:?} of {SECONDS} s recovered", video.end);
    assert!(video.end >= Duration::from_secs(3) && video.end <= Duration::from_secs(6));

    // only the header: nothing to keep
    std::fs::write(&part, &bytes[..200]).unwrap();
    assert_eq!(recover(&part).unwrap(), Recovery::Removed);
    assert_eq!(recover(&part).unwrap(), Recovery::Missing);
}
