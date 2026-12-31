//! Pinned pictures and the reading panel, drawn into a buffer at 100 and 150 %.

use super::*;
use crate::ocr::{Answer, Engine, LanguageChoice, Listing, OfferKind, Outcome as Read, Source};
use crate::ocr::{Panel, Screen};
use crate::pin::{Budget, Pin, Spot};

fn pin(name: &str, dark: bool, scale: f32, size: (u32, u32), bar: bool, status: &str) {
    let screen = screen();
    let slot = Budget::default().reserve(1).expect("room");
    let spot = Spot {
        work: Rect::from_edges(0, 0, 1920, 1040),
        dpi: (scale * 96.0) as u32,
        origin: None,
    };
    let picture = std::sync::Arc::new(page(size.0, size.1));
    let pin = Pin::new(picture, slot, spot, &theme(dark), |_| {}).expect("a window");
    // the reduced or whole picture comes from a worker
    crate::output::pump();
    pin.window().set_bar_shown(bar);
    pin.set_status(status, false);
    let px = |logical: f32| (logical * scale).round() as u32;
    let width = px(pin.window().get_wanted_width());
    let height = px(pin.window().get_wanted_height());
    let drawn = draw(&screen, scale, width, height);
    save(&shade(name, dark, scale), &drawn, width, height);
}

fn shade(name: &str, dark: bool, scale: f32) -> String {
    let theme = if dark { "dark" } else { "light" };
    let percent = if scale > 1.0 { "-150" } else { "" };
    format!("{name}-{theme}{percent}")
}

fn listing(selected: usize) -> Listing {
    Listing {
        languages: vec![
            LanguageChoice {
                tag: String::new(),
                name: "Automatic".to_owned(),
                search: "automatic".to_owned(),
                detail: "English (United States)".to_owned(),
                source: Source::Automatic,
                installed: true,
                user_preferred: true,
            },
            LanguageChoice {
                tag: "en-US".to_owned(),
                name: "English (United States)".to_owned(),
                search: "english en-us".to_owned(),
                detail: String::new(),
                source: Source::WindowsInstalled,
                installed: true,
                user_preferred: true,
            },
            LanguageChoice {
                tag: "zh-Hans-CN".to_owned(),
                name: "\u{4e2d}\u{6587}(\u{7b80}\u{4f53})".to_owned(),
                search: "chinese zh-cn".to_owned(),
                detail: String::new(),
                source: Source::WindowsInstalled,
                installed: true,
                user_preferred: false,
            },
            LanguageChoice {
                tag: "vi".to_owned(),
                name: "Ti\u{1ebf}ng Vi\u{1ec7}t".to_owned(),
                search: "tieng viet vietnamese vi".to_owned(),
                detail: "Download \u{b7} 16 MB".to_owned(),
                source: Source::TesseractDownload,
                installed: false,
                user_preferred: true,
            },
            LanguageChoice {
                tag: "ja-JP".to_owned(),
                name: "\u{65e5}\u{672c}\u{8a9e}".to_owned(),
                search: "japanese ja-jp".to_owned(),
                detail: "Download".to_owned(),
                source: Source::WindowsDownload {
                    capability: "Language.OCR~~~ja-JP~0.0.1.0",
                    english_name: "Japanese",
                },
                installed: false,
                user_preferred: false,
            },
            LanguageChoice {
                tag: "ko-KR".to_owned(),
                name: "\u{d55c}\u{ad6d}\u{c5b4}".to_owned(),
                search: "korean ko-kr".to_owned(),
                detail: "Download".to_owned(),
                source: Source::WindowsDownload {
                    capability: "Language.OCR~~~ko-KR~0.0.1.0",
                    english_name: "Korean",
                },
                installed: false,
                user_preferred: false,
            },
        ],
        language: selected,
        active_engine: if selected <= 2 {
            Some(Engine::Windows)
        } else {
            None
        },
    }
}

fn all_languages_listing() -> Listing {
    let mut languages = vec![LanguageChoice {
        tag: String::new(),
        name: "Automatic".to_owned(),
        search: "automatic".to_owned(),
        detail: "English (United States)".to_owned(),
        source: Source::Automatic,
        installed: true,
        user_preferred: true,
    }];
    // Installed first (en-US, zh-Hans-CN), then all remaining 32 Windows OCR FODs + Vietnamese.
    let installed_tags = ["en-US", "zh-Hans-CN"];
    for entry in tt_win::ocr::catalog::WINDOWS_OCR_LANGUAGES
        .iter()
        .filter(|e| installed_tags.contains(&e.tag))
    {
        languages.push(LanguageChoice {
            tag: entry.tag.to_owned(),
            name: entry.native_name.to_owned(),
            search: entry.english_name.to_ascii_lowercase(),
            detail: String::new(),
            source: Source::WindowsInstalled,
            installed: true,
            user_preferred: entry.tag == "en-US",
        });
    }
    languages.push(LanguageChoice {
        tag: "vi".to_owned(),
        name: "Ti\u{1ebf}ng Vi\u{1ec7}t".to_owned(),
        search: "tieng viet vietnamese vi".to_owned(),
        detail: "Download \u{b7} 16 MB".to_owned(),
        source: Source::TesseractDownload,
        installed: false,
        user_preferred: true,
    });
    for entry in tt_win::ocr::catalog::WINDOWS_OCR_LANGUAGES
        .iter()
        .filter(|e| !installed_tags.contains(&e.tag))
    {
        languages.push(LanguageChoice {
            tag: entry.tag.to_owned(),
            name: entry.native_name.to_owned(),
            search: entry.english_name.to_ascii_lowercase(),
            detail: "Download".to_owned(),
            source: Source::WindowsDownload {
                capability: entry.capability,
                english_name: entry.english_name,
            },
            installed: false,
            user_preferred: false,
        });
    }
    Listing {
        languages,
        language: 0,
        active_engine: Some(Engine::Windows),
    }
}

fn answered(panel: &mut Panel, selected: usize, outcome: Read) {
    let answer = Answer {
        flat: None,
        listing: listing(selected),
        outcome,
    };
    panel.show(answer);
}

fn panel(name: &str, dark: bool, scale: f32, show: impl FnOnce(&mut Panel)) {
    let screen = screen();
    let at = Screen {
        work: Rect::default(),
        dpi: 96,
        at: None,
    };
    let mut panel = Panel::new(None, at, &theme(dark), |_| {}).expect("a window");
    show(&mut panel);
    let window = panel.weak().upgrade().expect("shown");
    let width = (440.0 * scale).round() as u32;
    draw(&screen, scale, width, (700.0 * scale) as u32);
    let height = (window.get_wanted_height() * scale).round() as u32;
    let drawn = draw(&screen, scale, width, height);
    save(&shade(name, dark, scale), &drawn, width, height);
}

fn codes() -> Read {
    content("https://example.org/menu/spring?table=12&lang=en")
}

fn content(text: &str) -> Read {
    let found = |content: &str| {
        let code = qrcode::QrCode::new(content).expect("encodable");
        let side = code.width() + 8;
        let pixels = side * 4;
        let mut bgra = vec![255; pixels * pixels * 4];
        for (index, colour) in code.to_colors().iter().enumerate() {
            if *colour == qrcode::Color::Dark {
                let (column, row) = (index % code.width() + 4, index / code.width() + 4);
                for y in row * 4..row * 4 + 4 {
                    for x in column * 4..column * 4 + 4 {
                        bgra[(y * pixels + x) * 4..][..3].copy_from_slice(&[0, 0, 0]);
                    }
                }
            }
        }
        let picture = Picture::new(pixels as u32, pixels as u32, bgra).expect("size");
        tt_core::capture::qr::read(&picture)
    };
    Read::Codes(found(text))
}

const WORDS: &str = "Coast walk, three days\nStart at the north pier and follow the marked path \
                     south.\nDay  From        To          Distance\n1    North pier  Fern bay    14 km";

const ZH_WORDS: &str = "\u{4e2d}\u{6587}(\u{7b80}\u{4f53})\u{ff1a}\u{5c4f}\u{5e55}\u{6587}\u{5b57}\u{8bc6}\u{522b}\u{6d4b}\u{8bd5}\u{3002}\n\
                        \u{7b80}\u{4f53}\u{5b57}\u{3001}\u{6807}\u{70b9}\u{4e0e}\u{6570}\u{5b57} 123 \u{5747}\u{5e94}\u{5b8c}\u{6574}\u{663e}\u{793a}\u{3002}";

/// Each state in light and dark at 100 %, and in light and dark at 150 %.
macro_rules! shots {
    ($($test:ident: $name:literal, $show:expr;)*) => {$(
        mod $test {
            use super::*;

            #[test]
            fn light() {
                panel($name, false, 1.0, $show);
            }

            #[test]
            fn dark() {
                panel($name, true, 1.0, $show);
            }

            #[test]
            fn light_150() {
                panel($name, false, 1.5, $show);
            }

            #[test]
            fn dark_150() {
                panel($name, true, 1.5, $show);
            }
        }
    )*};
}

shots! {
    text: "read-text", |p| answered(p, 0, Read::Text(WORDS.to_owned()));
    picker: "read-picker", |p| {
        answered(p, 0, Read::Text(WORDS.to_owned()));
        p.weak().upgrade().expect("shown").set_picker_open(true);
    };
    all_languages: "read-all-languages", |p| {
        p.show(Answer {
            flat: None,
            listing: all_languages_listing(),
            outcome: Read::Text(WORDS.to_owned()),
        });
        let w = p.weak().upgrade().expect("shown");
        w.set_picker_max_height(1400.0);
        w.set_picker_open(true);
    };
    zh_text: "read-zh-text", |p| answered(p, 2, Read::Text(ZH_WORDS.to_owned()));
    zh_offer: "read-zh-offer", |p| answered(p, 2, Read::Offer(OfferKind::Windows {
        tag: "zh-Hans-CN".to_owned(),
        name: "\u{4e2d}\u{6587}(\u{7b80}\u{4f53})".to_owned(),
        english_name: "Chinese (Simplified)".to_owned(),
        capability: "Language.OCR~~~zh-CN~0.0.1.0",
        packaged: false,
    }));
    zh_installing: "read-zh-installing", |p| {
        answered(p, 2, Read::Cancelled);
        p.show_downloading_windows("zh-Hans-CN", "\u{4e2d}\u{6587}(\u{7b80}\u{4f53})");
    };
    working: "read-working", |p| { answered(p, 0, Read::Cancelled); p.show_working() };
    empty: "read-empty", |p| answered(p, 0, Read::Text(String::new()));
    offer: "read-missing", |p| answered(p, 3, Read::Offer(OfferKind::Tesseract { size: 16_282_164 }));
    windows_offer: "read-windows-offer", |p| answered(p, 4, Read::Offer(OfferKind::Windows {
        tag: "ja-JP".to_owned(),
        name: "\u{65e5}\u{672c}\u{8a9e}".to_owned(),
        english_name: "Japanese".to_owned(),
        capability: "Language.OCR~~~ja-JP~0.0.1.0",
        packaged: false,
    }));
    windows_installing: "read-windows-installing", |p| {
        answered(p, 4, Read::Cancelled);
        p.show_downloading_windows("ja-JP", "\u{65e5}\u{672c}\u{8a9e}");
    };
    downloading: "read-downloading", |p| {
        answered(p, 3, Read::Offer(OfferKind::Tesseract { size: 16_282_164 }));
        p.show_downloading_tesseract(16_282_164);
        p.show_progress(6_400_000, 16_282_164);
    };
    occupied: "read-occupied", |p| {
        answered(p, 3, Read::Offer(OfferKind::Tesseract { size: 16_282_164 }));
        p.show_download_failed("The folder %LOCALAPPDATA%\\TinyToys\\ocr\\tesseract-5.5.11 holds files TinyToys did not put there. Move them somewhere else, then try again. Nothing was downloaded.", true, false);
    };
    hidden: "read-qr-hidden", |p| answered(p, 0, content("https://example.org/\u{202e}gpj.exe"));
    failed: "read-failed", |p| p.show_download_failed("Download failed. Check the connection and try again. Nothing was installed.", true, false);
    policy_failed: "read-policy-failed", |p| p.show_download_failed("Updates are managed by your organization and blocked this Windows feature. Install it from Windows Settings or contact your IT administrator.", true, true);
    error: "read-error", |p| answered(p, 0, Read::Failed("Tesseract needs the Microsoft Visual C++ Redistributable."));
    link: "read-qr", |p| answered(p, 0, codes());
}

fn picker_on_short_screen(name: &str, dark: bool, work: Rect, dpi: u32) {
    let screen = screen();
    let scale = dpi as f32 / 96.0;
    let at = Screen {
        work,
        dpi,
        at: Some(Rect::from_edges(
            work.left() + 80,
            work.top() + 80,
            work.left() + 480,
            work.top() + 340,
        )),
    };
    let mut panel = Panel::new(None, at, &theme(dark), |_| {}).expect("a window");
    panel.show(Answer {
        flat: None,
        listing: all_languages_listing(),
        outcome: Read::Text(WORDS.to_owned()),
    });
    let window = panel.weak().upgrade().expect("shown");
    window.set_picker_open(true);
    let width = (440.0 * scale).round() as u32;
    // First pass lets Slint lay out the open picker so `fit_for_screen` sees real heights.
    draw(&screen, scale, width, work.height);
    panel.fit_for_screen();
    let height = (window.get_wanted_height() * scale).round() as u32;
    let margin = (8.0 * scale).round() as u32;
    assert!(
        window.get_picker_max_height() < 216.0,
        "picker list must shrink on short scaled screen: got {}",
        window.get_picker_max_height()
    );
    assert!(
        height + 2 * margin <= work.height,
        "panel height {height} + 2*{margin} exceeds work height {}",
        work.height
    );
    let drawn = draw(&screen, scale, width, height);
    let theme_name = if dark { "dark" } else { "light" };
    save(&format!("{name}-{theme_name}"), &drawn, width, height);
}

mod picker_short_scaled {
    use super::*;

    #[test]
    fn screen_1366x768_125_light() {
        // 1366x768 at 125 % with a 48 logical px (60 px) taskbar -> 1366x708 work area.
        picker_on_short_screen(
            "read-picker-1366x768-125",
            false,
            Rect::from_edges(0, 0, 1366, 708),
            120,
        );
    }

    #[test]
    fn screen_1366x768_125_dark() {
        picker_on_short_screen(
            "read-picker-1366x768-125",
            true,
            Rect::from_edges(0, 0, 1366, 708),
            120,
        );
    }

    #[test]
    fn screen_1920x1080_175_light() {
        // 1920x1080 at 175 % with a 48 logical px (84 px) taskbar -> 1920x996 work area.
        picker_on_short_screen(
            "read-picker-1920x1080-175",
            false,
            Rect::from_edges(0, 0, 1920, 996),
            168,
        );
    }

    #[test]
    fn screen_1920x1080_175_dark() {
        picker_on_short_screen(
            "read-picker-1920x1080-175",
            true,
            Rect::from_edges(0, 0, 1920, 996),
            168,
        );
    }
}

macro_rules! pins {
    ($($test:ident: $name:literal, $dark:literal, $scale:literal, $size:expr, $bar:literal, $status:literal;)*) => {$(
        #[test]
        fn $test() {
            pin($name, $dark, $scale, $size, $bar, $status);
        }
    )*};
}

pins! {
    pin_light: "pin", false, 1.0, (390, 230), true, "";
    pin_dark: "pin", true, 1.0, (390, 230), true, "";
    pin_light_150: "pin", false, 1.5, (390, 230), true, "";
    pin_dark_150: "pin", true, 1.5, (390, 230), true, "";
    pin_rest_light: "pin-rest", false, 1.0, (390, 230), false, "";
    pin_small_light: "pin-small", false, 1.0, (60, 40), true, "";
    pin_small_dark: "pin-small", true, 1.0, (60, 40), true, "";
    pin_status_light: "pin-status", false, 1.0, (390, 230), false, "Copied";
    pin_status_dark: "pin-status", true, 1.0, (390, 230), false, "Copied";
}
