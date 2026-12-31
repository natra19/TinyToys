//! Files that are not what they claim to be, and unusual ones.

use super::*;

fn try_both(path: &Path, folder: &Path) -> (Result<(), ReadError>, Result<(), ReadError>) {
    let opened = Preview::open(path, &temp(), (320, 320), &go()).and_then(|mut preview| {
        while preview.next(&go())?.is_some() {}
        preview.at(ms(1000), &go()).map(drop)
    });
    let part = folder.join("out.part");
    let request = TrimRequest {
        source: path,
        part: &part,
        name: "out.mp4",
        start: ms(500),
        end: ms(2500),
    };
    let trimmed = trim(&request, &go(), |_| {}).map(drop);
    assert!(!part.exists());
    let _ = std::fs::remove_file(folder.join("out.mp4"));
    (opened, trimmed)
}

#[test]
fn other_files_are_refused() {
    let _limit = time_limit(60);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("x.mp4");
    for content in [&b""[..], b"abc", b"GIF89a and more", &[0; 4096]] {
        std::fs::write(&path, content).unwrap();
        let (opened, trimmed) = try_both(&path, folder.path());
        assert!(matches!(opened, Err(ReadError::NotAnMp4)), "{opened:?}");
        assert!(matches!(trimmed, Err(ReadError::NotAnMp4)), "{trimmed:?}");
    }
    let missing = Preview::open(&folder.path().join("no.mp4"), &temp(), (1, 1), &go());
    assert!(matches!(missing, Err(ReadError::Io(_))));
    // the start of one and nothing that follows
    std::fs::write(&path, b"\0\0\0\x18ftypmp42\0\0\0\0mp42isom").unwrap();
    let (opened, trimmed) = try_both(&path, folder.path());
    assert!(opened.is_err() && trimmed.is_err());
}

/// Every result is fine as long as it comes, without a panic.
#[test]
fn damaged_files_end_with_a_result() {
    let _limit = time_limit(120);
    let folder = tempfile::tempdir().unwrap();
    let whole = std::fs::read(recording(folder.path(), true)).unwrap();
    let path = folder.path().join("x.mp4");
    for tenths in 1..10 {
        std::fs::write(&path, &whole[..whole.len() * tenths / 10]).unwrap();
        let _ = try_both(&path, folder.path());
    }
    let mut seed = 1u64;
    for _ in 0..60 {
        let mut broken = whole.clone();
        for _ in 0..8 {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            // headers are at the front: hit them more often than the pictures
            let reach = if seed & 1 == 0 { 2000 } else { broken.len() };
            let at = 8 + (seed >> 20) as usize % (reach.min(broken.len()) - 8);
            broken[at] = if seed & 2 == 0 {
                0xFF
            } else {
                (seed >> 8) as u8
            };
        }
        std::fs::write(&path, broken).unwrap();
        let _ = try_both(&path, folder.path());
    }
}

#[test]
fn an_odd_size_is_cropped_to_what_is_shown() {
    let _limit = time_limit(60);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("odd.mp4");
    {
        let _runtime = Runtime::start().unwrap();
        // not a multiple of 16: the decoder pads the picture
        let format = Format {
            width: 322,
            height: 182,
            ..FORMAT
        };
        let mut writer = Mp4Writer::open(&path, &format, false).unwrap();
        let (r, g, b) = COLOURS[1];
        let picture = nv12(322, 182, yuv(r, g, b));
        for i in 0..5 {
            writer
                .picture(&picture, ms(i * 100), ms(100), i == 0)
                .unwrap();
        }
        writer.finish().unwrap();
    }
    let mut preview = Preview::open(&path, &temp(), (4000, 4000), &go()).unwrap();
    assert_eq!((preview.info().width, preview.info().height), (322, 182));
    let picture = preview.at(ms(200), &go()).unwrap();
    assert_eq!((picture.width, picture.height), (322, 182));
    for (x, y) in [(0, 0), (321, 181), (160, 90)] {
        near(pixel(&picture, x, y), COLOURS[1]);
    }
}

/// Red on the left, blue on the right.
fn halves(path: &Path) {
    let _runtime = Runtime::start().unwrap();
    let mut writer = Mp4Writer::open(path, &FORMAT, false).unwrap();
    let (width, height) = (FORMAT.width as usize, FORMAT.height as usize);
    let (red, blue) = (yuv(220, 0, 0), yuv(0, 0, 220));
    let side = |x: usize| if x < width / 2 { red } else { blue };
    let mut data: Vec<u8> = (0..width * height).map(|i| side(i % width).0).collect();
    for i in 0..width * height / 4 {
        let colour = side(i % (width / 2) * 2);
        data.extend([colour.1, colour.2]);
    }
    for i in 0..5 {
        writer.picture(&data, ms(i * 100), ms(100), i == 0).unwrap();
    }
    writer.finish().unwrap();
}

/// Sets the display matrix of the video track, as a phone held upright does.
fn set_matrix(path: &Path, [a, b, c, d]: [i32; 4]) {
    let mut bytes = std::fs::read(path).unwrap();
    let at = bytes.windows(4).position(|w| w == b"tkhd").unwrap();
    assert_eq!(bytes[at + 4], 0, "a version 0 box");
    let matrix = at + 44;
    let fixed = [a << 16, b << 16, 0, c << 16, d << 16, 0, 0, 0, 1 << 30];
    for (i, value) in fixed.into_iter().enumerate() {
        bytes[matrix + 4 * i..matrix + 4 * i + 4].copy_from_slice(&value.to_be_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn a_rotated_video_is_shown_upright_and_stays_so_after_a_cut() {
    let _limit = time_limit(60);
    let folder = tempfile::tempdir().unwrap();
    let (red, blue) = ((220, 0, 0), (0, 0, 220));
    // the matrix, then where red must be: (x, y) of its side and of the blue one
    let cases = [
        // a quarter turn clockwise: left goes to the top
        ([0, 1, -1, 0], (96, 80), (96, 240)),
        // half a turn
        ([-1, 0, 0, -1], (240, 96), (80, 96)),
        // a quarter turn counter-clockwise: left goes to the bottom
        ([0, -1, 1, 0], (96, 240), (96, 80)),
    ];
    for (i, (matrix, red_at, blue_at)) in cases.into_iter().enumerate() {
        let path = folder.path().join(format!("{i}.mp4"));
        halves(&path);
        set_matrix(&path, matrix);
        let part = folder.path().join("a.part");
        let request = TrimRequest {
            source: &path,
            part: &part,
            name: &format!("{i} cut.mp4"),
            start: ms(0),
            end: ms(500),
        };
        let cut = trim(&request, &go(), |_| {}).unwrap().path;
        for path in [path, cut] {
            let mut preview = Preview::open(&path, &temp(), (400, 400), &go()).unwrap();
            let size = (preview.info().width, preview.info().height);
            let picture = preview.at(ms(0), &go()).unwrap();
            assert_eq!(size, (picture.width, picture.height));
            near(pixel(&picture, red_at.0, red_at.1), red);
            near(pixel(&picture, blue_at.0, blue_at.1), blue);
        }
    }
}
