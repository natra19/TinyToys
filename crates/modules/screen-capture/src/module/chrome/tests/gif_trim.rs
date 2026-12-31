//! The GIF parts of the recording windows and the trim window, in every state.

use std::path::PathBuf;
use std::time::Duration;

use tt_core::settings::RecordFormat;
use tt_win::record::read::Picture as Frame;

use super::*;
use crate::record::Choices;
use crate::record::card::{Clip, fill};
use crate::record::making::window::set_face as set_making;
use crate::record::making::{MakingFace, MakingState};
use crate::record::session::{Face, Phase, Saved};
use crate::record::text;
use crate::record::windows::set_face as set_bar;
use crate::shot::Place;
use crate::trim::trimmer::{Phase as Trim, TrimFace};
use crate::trim::{image, set_face as set_trim};
use crate::ui::{MakingWindow, RecordBarWindow, RecordCardWindow, RecordSetupWindow, TrimWindow};

fn settle<T: ComponentHandle>(stage: &mut Stage, component: &T) {
    component.show().expect("shown");
    let screen = stage.last.borrow().clone().expect("a window");
    let scale_factor = stage.scale;
    screen.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor });
    screen.set_size(PhysicalSize::new(WIDTH, HEIGHT));
    slint::platform::update_timers_and_animations();
    let mut scratch = vec![Rgb8Pixel::default(); (WIDTH * HEIGHT) as usize];
    screen.request_redraw();
    screen.draw_if_needed(|renderer| {
        renderer.render(&mut scratch, WIDTH as usize);
    });
    component.hide().expect("hidden");
}

fn setup_and_bar(stage: &mut Stage) {
    let gif = Choices {
        format: RecordFormat::Gif,
        ..Choices::default()
    };
    for (i, (choices, video)) in [
        (Choices::default(), true),
        (gif, true),
        (Choices::default(), false),
    ]
    .into_iter()
    .enumerate()
    {
        let window = themed!(stage, RecordSetupWindow);
        set_setup(&window, choices, video);
        let size = natural!(stage, window);
        stage.lay(&window, rect(20, 20 + 140 * i as i32, size.0, size.1));
    }
    let window = themed!(stage, RecordBarWindow);
    set_bar(
        &window,
        &Face {
            phase: Phase::Recording,
            asking: false,
            time: "00:12 / 00:30".to_owned(),
            system: false,
            microphone: false,
            sound_label: "A GIF has no sound".to_owned(),
            hint: String::new(),
            footer: "Stop  Win+Shift+E".to_owned(),
            pause_tip: String::new(),
            stop_tip: String::new(),
            discard_tip: String::new(),
        },
    );
    settle(stage, &window);
    let size = natural!(stage, window);
    stage.lay(&window, rect(20, 460, size.0, size.1));
}

fn making(stage: &mut Stage) {
    let faces = [
        (MakingState::Making, ""),
        (MakingState::Asking, ""),
        (MakingState::Failed, text::GIF_DISK_FULL),
        (MakingState::Failed, text::GIF_NOT_WRITTEN),
    ];
    for (i, (state, reason)) in faces.into_iter().enumerate() {
        let window = themed!(stage, MakingWindow);
        set_making(
            &window,
            &MakingFace {
                state,
                progress: 0.4,
                reason,
            },
        );
        settle(stage, &window);
        let size = stage.size_of(272.0, window.get_wanted_height());
        let (column, row) = (i as i32 % 2, i as i32 / 2);
        stage.lay(
            &window,
            rect(20 + 450 * column, 20 + 300 * row, size.0, size.1),
        );
    }
}

fn card(stage: &mut Stage, at: (i32, i32), name: &str, warnings: Vec<&'static str>) {
    let clip = Clip {
        saved: Saved {
            path: PathBuf::from(r"C:\Users\x\Videos\TinyToys").join(name),
            bytes: 3_565_158,
            duration: Duration::from_secs(30),
            warnings,
        },
        place: Place {
            work: stage.monitor().work,
            dpi: stage.monitor().dpi,
        },
        picture: Picture::new(254, 142, vec![180; 254 * 142 * 4]),
    };
    let window = themed!(stage, RecordCardWindow);
    fill(&window, &clip);
    settle(stage, &window);
    let size = stage.size_of(272.0, window.get_wanted_height());
    stage.lay(&window, rect(at.0, at.1, size.0, size.1));
}

/// A made-up window with three coloured cards, as the recording of a page.
fn frame(width: u32, height: u32, shift: u32) -> Frame {
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let inside = x > width / 8 && x < width * 7 / 8 && y > height / 8 && y < height * 7 / 8;
            let band =
                y > height / 2 && y < height * 3 / 4 && (x + shift) % (width / 4) > width / 40;
            let colour = if inside && band {
                [[207, 224, 214], [241, 223, 194], [214, 220, 240]]
                    [((x + shift) / (width / 4) % 3) as usize]
            } else if inside {
                [250, 250, 252]
            } else {
                [143, 166, 180]
            };
            rgba.extend([colour[0], colour[1], colour[2], 255]);
        }
    }
    Frame {
        time: Duration::ZERO,
        width,
        height,
        rgba,
    }
}

fn trim_face(phase: Trim, error: &'static str) -> TrimFace {
    TrimFace {
        phase,
        start: 0.07,
        end: 0.91,
        at: 0.3,
        time: "0:12.4 / 0:42.0".to_owned(),
        length: "0:35.2".to_owned(),
        range: "Start 0:03.0 \u{b7} End 0:38.2".to_owned(),
        note: "Cuts snap to key frames, up to 1 s apart.".to_owned(),
        error,
        progress: 0.6,
        reminded: false,
    }
}

/// The trim window on a picture of its own size.
fn trim_window(dark: bool, scale: f32, tall: f32, name: &str, face: &TrimFace) {
    let stage = Stage::new(dark, scale);
    let window = themed!(stage, TrimWindow);
    window.set_tall(tall);
    if face.phase != Trim::Loading && face.phase != Trim::Broken {
        window.set_picture(image(&frame(736, 390, 0)));
        let thumbs: Vec<slint::Image> = (0..12).map(|i| image(&frame(160, 96, i * 17))).collect();
        window.set_thumbs(slint::ModelRc::new(slint::VecModel::from(thumbs)));
        set_trim(
            &window,
            face,
            Duration::from_secs(3),
            Duration::from_millis(38_200),
        );
    } else {
        let empty = TrimFace {
            time: String::new(),
            length: String::new(),
            range: String::new(),
            note: String::new(),
            start: 0.0,
            end: 1.0,
            at: 0.0,
            ..face.clone()
        };
        set_trim(&window, &empty, Duration::ZERO, Duration::ZERO);
    }
    window.show().expect("shown");
    let screen = stage.last.borrow().clone().expect("a window");
    screen.dispatch_event(WindowEvent::ScaleFactorChanged {
        scale_factor: scale,
    });
    let (width, height) = stage.size_of(crate::trim::SIZE.0, tall);
    screen.set_size(PhysicalSize::new(width, height));
    let mut buffer = vec![Rgb8Pixel::default(); (width * height) as usize];
    for _ in 0..2 {
        slint::platform::update_timers_and_animations();
        screen.request_redraw();
        screen.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, width as usize);
        });
    }
    let Some(folder) = std::env::var_os("TT_SHOTS") else {
        return;
    };
    let theme = if dark { "dark" } else { "light" };
    let percent = (scale * 100.0) as u32;
    let path = PathBuf::from(folder).join(format!("trim-{name}-{percent}-{theme}.png"));
    let file = std::fs::File::create(path).expect("file");
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let bytes: Vec<u8> = buffer.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    let mut writer = encoder.write_header().expect("header");
    writer.write_image_data(&bytes).expect("pixels");
}

fn gif(dark: bool, scale: f32) {
    let percent = (scale * 100.0) as u32;
    let mut stage = Stage::new(dark, scale);
    setup_and_bar(&mut stage);
    stage.save(&format!("gif-setup-bar-{percent}"));
    stage.clear();
    making(&mut stage);
    stage.save(&format!("gif-making-{percent}"));
    stage.clear();
    card(
        &mut stage,
        (20, 20),
        "Recording 2026-12-29 14-20-05.gif",
        vec![text::GIF_LIMIT],
    );
    card(
        &mut stage,
        (450, 20),
        "Recording 2026-12-29 14-20-05.mp4",
        Vec::new(),
    );
    card(
        &mut stage,
        (880, 20),
        "Recording 2026-12-29 14-20-05 (trimmed).mp4",
        vec!["Only the first sound track was copied."],
    );
    stage.save(&format!("gif-cards-{percent}"));
}

fn trim(dark: bool, scale: f32) {
    // the platform is set once a thread
    for (name, face) in [
        ("loading", trim_face(Trim::Loading, "")),
        ("ready", trim_face(Trim::Ready, "")),
        ("playing", trim_face(Trim::Playing, "")),
        ("saving", trim_face(Trim::Saving, "")),
        ("asking", trim_face(Trim::Asking, "")),
        (
            "error",
            trim_face(Trim::Ready, "Not saved: the disk is full."),
        ),
        (
            "broken",
            trim_face(Trim::Broken, "The file was moved or deleted."),
        ),
    ] {
        let tall = crate::trim::SIZE.1;
        std::thread::spawn(move || trim_window(dark, scale, tall, name, &face))
            .join()
            .expect("drawn");
    }
}

#[test]
fn gif_and_trim_light() {
    gif(false, 1.0);
}

#[test]
fn gif_and_trim_dark() {
    gif(true, 1.0);
}

#[test]
fn gif_and_trim_light_at_150_percent() {
    gif(false, 1.5);
}

#[test]
fn gif_and_trim_dark_at_150_percent() {
    gif(true, 1.5);
}

#[test]
fn trim_window_light() {
    trim(false, 1.0);
}

#[test]
fn trim_window_dark() {
    trim(true, 1.0);
}

#[test]
fn trim_window_light_at_150_percent() {
    trim(false, 1.5);
}

#[test]
fn trim_window_dark_at_150_percent() {
    trim(true, 1.5);
}

#[test]
fn the_setup_says_what_an_mp4_is_missing_and_a_gif_needs_no_sound() {
    let _stage = Stage::new(false, 1.0);
    let window = RecordSetupWindow::new().expect("a window");
    set_setup(&window, Choices::default(), false);
    assert!(!window.get_can_record());
    assert_eq!(window.get_hint(), text::NEEDS_MEDIA_PACK);
    set_setup(&window, Choices::default().other_format(), false);
    assert!(window.get_can_record() && !window.get_system_sound());
    assert_eq!(window.get_hint(), text::GIF_HINT);
}

#[test]
fn a_gif_card_has_no_trim() {
    assert!(crate::record::card::is_mp4(std::path::Path::new("a.MP4")));
    assert!(!crate::record::card::is_mp4(std::path::Path::new("a.gif")));
}

/// The bar with `Save a copy` stays in sight on 1080p at 200 %.
#[test]
fn trim_window_on_a_small_screen() {
    let reminded = TrimFace {
        reminded: true,
        ..trim_face(Trim::Saving, "")
    };
    for (name, scale, tall, face) in [
        ("low-ready", 2.0, 452.0, trim_face(Trim::Ready, "")),
        ("low-asking", 2.0, 452.0, trim_face(Trim::Asking, "")),
        ("low-ready-125", 1.25, 526.0, trim_face(Trim::Ready, "")),
        ("reminded", 1.0, crate::trim::SIZE.1, reminded),
    ] {
        std::thread::spawn(move || trim_window(false, scale, tall, name, &face))
            .join()
            .expect("drawn");
    }
}
