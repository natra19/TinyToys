//! The real engine, downloaded through [`Tesseract::install`] into a new temporary folder that
//! is deleted afterwards. Needs the network and runs a third-party program: only on request.

use std::fs;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use tt_core::capture::Picture;

use super::super::child::peak;
use super::super::{RunError, Status, Tesseract};
use super::render::{Placed, Style, render};
use crate::http::Cancel;
use crate::ocr;

const SENTENCES: [&str; 8] = [
    "Trời hôm nay nắng đẹp, chúng tôi rủ nhau ra bờ hồ dạo mát.",
    "Mẹ dặn: đừng quên mua rau muống, đậu phụ và nửa ký thịt bò.",
    "Những đứa trẻ ngỡ ngàng nhìn đàn bướm vỗ cánh giữa vườn hoa.",
    "TIẾNG VIỆT CÓ DẤU: ĂN Ở HIỀN LÀNH, UỐNG NƯỚC NHỚ NGUỒN.",
    "Hóa đơn số 4821 ngày 15/03/2027, tổng cộng 1.250.000 đồng.",
    "Xem thêm tại https://example.com/tai-lieu?trang=12 trước thứ Sáu.",
    "Kỹ sư Nguyễn Thị Huệ sẽ gửi bản vẽ sửa đổi vào buổi chiều.",
    "Quỷ quyệt, khuỷu tay, ngoằn ngoèo, khúc khuỷu, thuở ấu thơ.",
];

const PLAIN: Style = Style {
    face: "Segoe UI",
    px: 16,
    dark: false,
};

struct Sample {
    name: String,
    picture: Picture,
    expected: Vec<String>,
}

/// `lines` one below the other.
fn page(name: String, lines: &[&str], style: Style) -> Sample {
    let step = style.px * 3 / 2;
    let placed: Vec<Placed> = lines
        .iter()
        .zip(0..)
        .map(|(text, row)| Placed {
            text,
            left: 12,
            top: 10 + row * step,
        })
        .collect();
    let width = (style.px * 40) as u32;
    let height = (20 + step * lines.len() as i32) as u32;
    Sample {
        name,
        picture: render(&placed, style, width, height),
        expected: lines.iter().map(|line| (*line).to_owned()).collect(),
    }
}

fn samples() -> Vec<Sample> {
    let mut out = Vec::new();
    for face in ["Segoe UI", "Times New Roman"] {
        for (index, px) in [12, 14, 16, 20, 24, 32].into_iter().enumerate() {
            for dark in [false, true] {
                let at = (index * 2 + usize::from(dark)) % SENTENCES.len();
                let lines = [SENTENCES[at], SENTENCES[(at + 3) % SENTENCES.len()]];
                let theme = if dark { "dark" } else { "light" };
                let name = format!("{face} {px} {theme}");
                out.push(page(name, &lines, Style { face, px, dark }));
            }
        }
    }
    let style = PLAIN;
    out.push(columns(style));
    let long: Vec<&str> = SENTENCES.iter().copied().cycle().take(240).collect();
    out.push(page("long, 240 lines".to_owned(), &long[..], style));
    out.push(Sample {
        name: "shapes without text".to_owned(),
        picture: no_text(),
        expected: Vec::new(),
    });
    out.push(Sample {
        name: "empty".to_owned(),
        picture: render(&[], style, 640, 400),
        expected: Vec::new(),
    });
    out
}

/// Shapes and gradients without any letter: whatever is read from it is made up.
fn no_text() -> Picture {
    let mut picture = render(&[], PLAIN, 640, 400);
    for (at, pixel) in picture
        .bgra_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let (x, y) = (at % 640, at / 640);
        if (40..200).contains(&x) && (40..120).contains(&y) {
            pixel[..3].copy_from_slice(&[180, 90, 30]);
        } else if (x as i32 - 450).pow(2) + (y as i32 - 200).pow(2) < 90 * 90 {
            pixel[..3].fill((x % 256) as u8);
        } else if y > 300 && (x / 8 + y / 8) % 2 == 0 {
            pixel[..3].fill(120);
        }
    }
    picture
}

/// Two columns of short lines, read column by column.
fn columns(style: Style) -> Sample {
    let left = [
        "Cà phê sữa đá",
        "Bánh mì trứng",
        "Phở bò tái nạm",
        "Chè đậu xanh",
    ];
    let right = [
        "Giá mười lăm nghìn",
        "Giá hai mươi nghìn",
        "Giá bốn mươi nghìn",
        "Giá mười hai nghìn",
    ];
    let column = |texts: &'static [&'static str; 4], x: i32| {
        texts.iter().zip(0..).map(move |(text, row)| Placed {
            text,
            left: x,
            top: 12 + row * 26,
        })
    };
    let left: &'static [&'static str; 4] = Box::leak(Box::new(left));
    let right: &'static [&'static str; 4] = Box::leak(Box::new(right));
    let placed: Vec<Placed> = column(left, 12).chain(column(right, 420)).collect();
    Sample {
        name: "two columns".to_owned(),
        picture: render(&placed, style, 700, 130),
        expected: left.iter().chain(right).map(|l| (*l).to_owned()).collect(),
    }
}

/// Character error rate in percent, line breaks and runs of spaces counted as one space.
fn error_rate(expected: &str, read: &str) -> f64 {
    let plain = |text: &str| -> Vec<char> {
        text.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .collect()
    };
    let (expected, read) = (plain(expected), plain(read));
    let mut row: Vec<usize> = (0..=read.len()).collect();
    for (i, want) in expected.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, got) in read.iter().enumerate() {
            let change = diagonal + usize::from(want != got);
            diagonal = row[j + 1];
            row[j + 1] = change.min(row[j] + 1).min(row[j + 1] + 1);
        }
    }
    100.0 * row[read.len()] as f64 / expected.len().max(1) as f64
}

#[test]
#[ignore = "downloads from the network and runs the third-party engine"]
fn h3_reads_vietnamese_with_the_downloaded_engine() {
    let _turn = super::turn();
    let temp = tempfile::tempdir().expect("temp folder");
    let root = temp.path().join("ocr");
    let engine = Tesseract::new(root.clone());
    assert_eq!(engine.status(), Status::NotInstalled);

    let started = Instant::now();
    let (mut calls, mut seen) = (0, (0, 0));
    engine
        .install(&Cancel::new(), &mut |done, total| {
            calls += 1;
            seen = (done, total);
        })
        .expect("installed");
    println!(
        "INSTALL {:.1} s, {calls} progress calls, {} of {} bytes",
        started.elapsed().as_secs_f64(),
        seen.0,
        seen.1
    );
    assert_eq!(engine.status(), Status::Installed);

    let available = ocr::languages().expect("readers");
    let tags: Vec<_> = available.iter().map(|l| l.tag.as_str()).collect();
    let windows = ocr::matching(&available, "vi").or_else(|| ocr::matching(&available, "en"));
    println!(
        "WINDOWS readers {tags:?}, compared: {:?}",
        windows.map(|l| &l.tag)
    );

    let mut failures = 0;
    for sample in samples() {
        let expected = sample.expected.join("\n");
        let (width, height) = (sample.picture.width(), sample.picture.height());
        let started = Instant::now();
        let read = engine.read(&sample.picture, &Cancel::new());
        let seconds = started.elapsed().as_secs_f64();
        let memory = peak::BYTES.load(Ordering::Acquire) >> 20;
        let other = windows.map(|language| {
            let read = ocr::read(&sample.picture, &language.tag, &Cancel::new());
            error_rate(&expected, &read.unwrap_or_default())
        });
        match read {
            Ok(text) => {
                let rate = error_rate(&expected, &text);
                println!(
                    "SAMPLE {} | {width}x{height} | {rate:.1} % | {seconds:.2} s | {memory} MB | \
                     lines {}/{} | windows {:.1} %",
                    sample.name,
                    text.lines().count(),
                    sample.expected.len(),
                    other.unwrap_or(f64::NAN),
                );
                if rate > 3.0 || text.lines().count() != sample.expected.len() {
                    let shown: String = text.chars().take(400).collect();
                    println!("  GOT {shown:?}");
                }
            }
            Err(error) => {
                failures += 1;
                println!(
                    "SAMPLE {} | {width}x{height} | FAILED {error} | {seconds:.2} s",
                    sample.name
                );
            }
        }
    }

    let long: Vec<&str> = SENTENCES.iter().copied().cycle().take(600).collect();
    let style = PLAIN;
    let large = page("large".to_owned(), &long, style).picture;
    let started = Instant::now();
    let whole = engine.read(&large, &Cancel::new());
    println!(
        "LARGE {}x{}: {:?} in {:.1} s, {} MB",
        large.width(),
        large.height(),
        whole.as_ref().map(String::len).map_err(ToString::to_string),
        started.elapsed().as_secs_f64(),
        peak::BYTES.load(Ordering::Acquire) >> 20
    );
    let cancel = Cancel::new();
    let stopper = cancel.clone();
    let canceller = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        let asked = Instant::now();
        stopper.cancel();
        asked
    });
    let result = engine.read(&large, &cancel);
    let noticed = Instant::now();
    let asked = canceller.join().expect("canceller");
    println!(
        "CANCEL {}x{}: {:?} after {} ms",
        large.width(),
        large.height(),
        result.as_ref().map(String::len),
        noticed.saturating_duration_since(asked).as_millis()
    );
    assert!(matches!(result, Err(RunError::Cancelled)));

    engine.remove().expect("removed");
    assert_eq!(engine.status(), Status::NotInstalled);
    let left = fs::read_dir(&root).map_or(0, |entries| entries.count());
    println!("REMOVE left {left} entries");
    assert_eq!(left, 0);
    assert_eq!(failures, 0);
}
