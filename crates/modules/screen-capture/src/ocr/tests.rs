//! The panel with stand-in engines, feature installer, clipboard and browser.
//! Nothing is downloaded, elevated, installed or removed on this PC.

use slint::Model;
use tt_core::capture::Rect;
use tt_core::capture::document::{Colour, HideStyle, Shape, Style, Width};
use tt_win::ocr::OcrError;
use tt_win::ocr::fod::FodError;
use tt_win::ocr::tesseract::{InstallError, RunError};

use super::*;
use crate::ui::{ReadView, ReadWindow};

mod fakes;

use fakes::*;

#[test]
fn text_is_read_by_windows_with_automatic_and_one_unified_language_list() {
    let t = setup();
    t.read(plain());
    assert_eq!(t.view(), ReadView::Text);
    assert_eq!(t.window().get_text(), "words in en-US");
    assert_eq!(t.note(), "Read on this PC. You can edit before copying.");
    assert_eq!(
        t.window().get_language_label(),
        "Automatic (English (United States))"
    );
    // Engine is exposed only as a tooltip, never a separate switcher.
    assert!(t.window().get_engine_tip().contains("Windows"));
    assert!(!t.shows("cap-ocr-engine"));

    let items = t.items();
    assert_eq!(items[0].name, "Automatic");
    assert!(items[0].installed);
    // User's Windows language first among installed, then other installed, then downloadable.
    assert_eq!(items[1].name, "English (United States)");
    assert!(items[1].installed);
    assert_eq!(items[2].name, "Deutsch");
    assert!(items[2].installed);
    // All remaining Windows OCR languages + Vietnamese appear below as downloadable.
    assert!(items.len() >= 35, "Automatic + 34 Windows + Vietnamese");
    let first_download = items
        .iter()
        .position(|i| !i.installed)
        .expect("downloadable languages");
    assert_eq!(items[first_download].section, "Available to download");
    assert!(items[first_download..].iter().all(|i| !i.installed));
    let vi = items
        .iter()
        .find(|i| i.name == "Ti\u{1ebf}ng Vi\u{1ec7}t")
        .expect("Vietnamese listed by its own name");
    assert_eq!(vi.detail, "Download \u{b7} 16 MB");

    t.window().set_text("edited".into());
    t.click(ReadWindow::invoke_copy);
    assert_eq!(*t.clicks.0.borrow(), ["copy edited"]);
    assert_eq!(t.note(), "Copied");
}

#[test]
fn search_finds_languages_by_native_name_english_name_folded_diacritics_and_tag() {
    let t = setup();
    t.read(plain());

    t.search("japanese");
    assert_eq!(t.items().len(), 1);
    assert_eq!(t.items()[0].name, "\u{65e5}\u{672c}\u{8a9e}");

    t.search("tieng viet");
    assert_eq!(t.items().len(), 1);
    assert_eq!(t.items()[0].name, "Ti\u{1ebf}ng Vi\u{1ec7}t");

    t.search("vietnamese");
    assert_eq!(t.items().len(), 1);
    assert_eq!(t.items()[0].name, "Ti\u{1ebf}ng Vi\u{1ec7}t");

    t.search("ko-kr");
    assert_eq!(t.items().len(), 1);
    assert_eq!(t.items()[0].name, "\u{d55c}\u{ad6d}\u{c5b4}");

    t.search("");
    assert!(t.items().len() >= 35);
}

#[test]
fn user_windows_languages_appear_on_top_including_vietnamese() {
    let t = setup();
    t.fake.state().user_languages =
        vec!["vi-VN".to_owned(), "ja-JP".to_owned(), "en-US".to_owned()];
    t.read(plain());
    let items = t.items();
    // Automatic first, then installed user language (en-US), then other installed (Deutsch),
    // then downloadable user languages (Tiếng Việt, 日本語) at the top of downloadable.
    assert_eq!(items[0].name, "Automatic");
    assert_eq!(items[1].name, "English (United States)");
    assert_eq!(items[2].name, "Deutsch");
    assert_eq!(items[3].name, "Ti\u{1ebf}ng Vi\u{1ec7}t");
    assert_eq!(items[4].name, "\u{65e5}\u{672c}\u{8a9e}");
}

#[test]
fn a_chosen_language_is_read_again_and_remembered() {
    let t = setup();
    t.read(plain());
    t.choose("Deutsch");
    assert_eq!(t.window().get_text(), "words in de-DE");
    assert_eq!(*t.remembered.borrow(), ["de-DE"]);
}

#[test]
fn missing_windows_language_asks_once_downloads_and_reads_at_once() {
    let t = setup();
    t.read(plain());
    t.choose("\u{65e5}\u{672c}\u{8a9e}");
    assert_eq!(t.view(), ReadView::Offer);
    assert_eq!(t.window().get_primary_text(), "Download");
    let body = t.window().get_body();
    for told in [
        "Language.OCR~~~ja-JP~0.0.1.0",
        "Windows Update",
        "administrator permission",
    ] {
        assert!(body.contains(told), "{told} missing from {body}");
    }
    assert_eq!(
        t.calls(),
        ["windows en-US"],
        "nothing installed before click"
    );

    t.click(ReadWindow::invoke_primary);
    assert_eq!(
        t.calls(),
        ["windows en-US", "install-fod ja-JP", "windows ja-JP"]
    );
    assert_eq!(t.view(), ReadView::Text);
    assert_eq!(t.window().get_text(), "words in ja-JP");
    assert_eq!(t.changed.get(), 1);
    assert_eq!(*t.remembered.borrow(), ["ja-JP"]);
}

#[test]
fn packaged_app_never_elevates_and_opens_windows_language_settings_instead() {
    let t = setup();
    t.fake.state().packaged = true;
    t.read(plain());
    t.choose("\u{65e5}\u{672c}\u{8a9e}");
    assert_eq!(t.view(), ReadView::Offer);
    assert_eq!(t.window().get_primary_text(), "Open Windows Settings");
    t.click(ReadWindow::invoke_primary);
    assert_eq!(t.calls(), ["windows en-US"], "DISM was never called");
    assert_eq!(*t.clicks.0.borrow(), ["open-language-settings"]);
}

#[test]
fn windows_fod_failures_say_why_for_policy_offline_and_uac_cancel() {
    let t = setup();
    for (error, expected_phrase, suggests_settings) in [
        (FodError::BlockedByPolicy, "organization", true),
        (FodError::Offline, "internet connection", true),
        (FodError::UserCancelled, "not granted", false),
        (FodError::DiskFull, "disk is full", false),
        (FodError::RebootRequired, "restart", false),
    ] {
        t.fake.state().fod_error = Some(error);
        t.read(plain());
        t.choose("\u{65e5}\u{672c}\u{8a9e}");
        t.click(ReadWindow::invoke_primary);
        assert_eq!(t.view(), ReadView::Message);
        assert!(
            t.note().contains(expected_phrase),
            "{error:?}: {}",
            t.note()
        );
        assert_eq!(
            t.window().get_primary_text(),
            if suggests_settings {
                "Open Windows Settings"
            } else {
                "Try again"
            }
        );
    }
}

#[test]
fn vietnamese_is_offered_and_read_after_the_download() {
    let t = setup();
    t.read(plain());
    t.choose("Ti\u{1ebf}ng Vi\u{1ec7}t");
    assert_eq!(t.view(), ReadView::Offer);
    assert_eq!(t.window().get_primary_text(), "Download (16 MB)");
    let body = t.window().get_body();
    for told in ["16 MB", "nuget.org", "github.com", "third-party", "hash"] {
        assert!(body.contains(told), "{told}");
    }
    assert_eq!(t.calls(), ["windows en-US"], "nothing before the click");
    t.click(ReadWindow::invoke_primary);
    assert_eq!(t.calls(), ["windows en-US", "install", "tesseract"]);
    assert_eq!(t.view(), ReadView::Text);
    assert_eq!(t.window().get_text(), "Ti\u{1ebf}ng Vi\u{1ec7}t");
    assert!(t.window().get_engine_tip().contains("Tesseract"));
    assert_eq!(t.changed.get(), 1);
}

#[test]
fn a_failed_download_says_why_and_offers_to_try_again() {
    let t = setup();
    t.fake.state().install_error = Some(|| InstallError::Mismatch);
    t.read(plain());
    t.choose("Ti\u{1ebf}ng Vi\u{1ec7}t");
    t.click(ReadWindow::invoke_primary);
    assert_eq!(t.view(), ReadView::Message);
    assert!(t.note().contains("Nothing was installed."), "{}", t.note());
    assert_eq!(t.window().get_primary_text(), "Try again");
    assert_eq!(t.window().get_secondary_text(), "Use English");
    assert_eq!(t.changed.get(), 0);
    t.click(ReadWindow::invoke_secondary);
    assert_eq!(t.window().get_text(), "words in en-US");
}

#[test]
fn a_cancelled_download_returns_to_the_offer() {
    let t = setup();
    t.fake.state().install_error = Some(|| InstallError::Cancelled);
    t.read(plain());
    t.choose("Ti\u{1ebf}ng Vi\u{1ec7}t");
    t.click(ReadWindow::invoke_primary);
    assert_eq!(t.view(), ReadView::Offer);
}

#[test]
fn closing_the_panel_cancels_and_drops_the_late_answer() {
    let t = setup();
    t.reading.read(plain(), None);
    let window = t.reading.window().expect("a panel");
    t.reading.close();
    assert!(t.fake.state().cancels[0].is_cancelled());
    assert!(window.upgrade().is_none(), "hidden, not only dropped");
    settle();
    assert!(t.reading.window().is_none());
}

#[test]
fn a_new_reading_replaces_the_panel_and_cancels_the_old_one() {
    let t = setup();
    t.reading.read(plain(), None);
    let first = t.reading.window().expect("a panel");
    t.read(plain());
    assert!(first.upgrade().is_none());
    assert!(t.fake.state().cancels[0].is_cancelled());
    assert_eq!(t.view(), ReadView::Text);
}

#[test]
fn off_cancels_and_closes() {
    let t = setup();
    t.reading.read(plain(), None);
    let window = t.reading.window().expect("a panel");
    drop(t.reading);
    assert!(t.fake.state().cancels[0].is_cancelled());
    assert!(window.upgrade().is_none());
}

#[test]
fn a_hidden_area_is_not_read() {
    let t = setup();
    let mut drawn = plain();
    let style = Style {
        colour: Colour::Red,
        width: Width::Medium,
        ..Style::default()
    };
    let area = Rect::from_edges(0, 0, 10, 10);
    let hide = Shape::Hide {
        area,
        style: HideStyle::Solid,
    };
    drawn.document.add(hide, style).expect("added");
    t.read(drawn);
    assert_eq!(t.fake.state().pixel, [0x18, 0x14, 0x11, 255]);
}

#[test]
fn a_web_address_in_a_code_is_opened_only_on_a_click() {
    let t = setup();
    t.read(qr("https://example.org/menu"));
    assert_eq!(t.view(), ReadView::Codes);
    let code = t.window().get_codes().row_data(0).expect("one");
    assert_eq!(code.text, "https://example.org/menu");
    assert!(code.link);
    assert!(t.calls().is_empty(), "no text is read after a code");
    assert!(t.clicks.0.borrow().is_empty(), "nothing opens by itself");
    t.click(|w| w.invoke_open_code(-1));
    t.click(|w| w.invoke_copy_code(0));
    assert_eq!(
        *t.clicks.0.borrow(),
        [
            "open https://example.org/menu",
            "copy https://example.org/menu"
        ]
    );
}

#[test]
fn other_content_of_a_code_is_never_opened() {
    let t = setup();
    t.read(qr("file:///C:/Windows/notepad.exe"));
    assert!(!t.window().get_codes().row_data(0).expect("one").link);
    t.click(|w| w.invoke_open_code(0));
    t.click(|w| w.invoke_open_code(-1));
    assert!(t.clicks.0.borrow().is_empty());
}

#[test]
fn every_reading_error_has_its_own_line() {
    let t = setup();
    t.fake.state().windows_error = Some(OcrError::TimedOut);
    t.read(plain());
    assert_eq!(t.note(), "Reading took too long. Try a smaller area.");
    assert!(t.window().get_error());
    t.fake.state().installed = true;
    let errors: [fn() -> RunError; 4] = [
        || RunError::Damaged,
        || RunError::RuntimeMissing,
        || RunError::PictureTooLarge,
        || RunError::Failed(1),
    ];
    let mut seen = Vec::new();
    for error in errors {
        t.fake.state().engine_error = Some(error);
        t.read(plain());
        t.choose("Ti\u{1ebf}ng Vi\u{1ec7}t");
        assert!(t.window().get_error());
        seen.push(t.note());
    }
    seen.dedup();
    assert_eq!(seen.len(), errors.len());
    assert_eq!(
        seen[1],
        "Tesseract needs the Microsoft Visual C++ Redistributable."
    );
}

#[test]
fn every_install_error_has_a_text_but_a_cancel() {
    use super::texts::install_error;
    let kind = std::io::ErrorKind::PermissionDenied;
    for error in [
        InstallError::Refused(403),
        InstallError::Mismatch,
        InstallError::DiskFull,
        InstallError::Folder(kind),
        InstallError::Busy,
        InstallError::Occupied("C:\\x".into()),
    ] {
        assert!(install_error(&error).is_some_and(|text| !text.is_empty()));
    }
    assert_eq!(install_error(&InstallError::Cancelled), None);
}

#[test]
fn the_offer_from_settings_downloads_without_a_picture() {
    let t = setup();
    let screen = Screen {
        work: Rect::default(),
        dpi: 96,
        at: None,
    };
    t.reading.offer(screen);
    assert_eq!(t.view(), ReadView::Offer);
    t.click(ReadWindow::invoke_primary);
    assert_eq!(t.view(), ReadView::Message);
    assert!(t.note().starts_with("Ti\u{1ebf}ng Vi\u{1ec7}t is ready."));
    assert_eq!(t.calls(), ["install"]);
}

#[test]
fn remove_deletes_and_says_when_the_engine_is_busy() {
    let t = setup();
    t.fake.state().installed = true;
    let notices = t.reading.notices().expect("written");
    assert!(notices.starts_with(t.folder.path()));
    let text = std::fs::read_to_string(&notices).expect("there");
    for named in ["libtiff", "zlib", "Independent JPEG Group"] {
        assert!(text.contains(named), "{named}");
    }
    assert_eq!(t.reading.remove(), Ok(()));
    assert!(!notices.exists());
    assert_eq!(t.changed.get(), 1);
    t.fake.state().remove_busy = true;
    assert_eq!(
        t.reading.remove(),
        Err("The engine is in use. Try again in a moment.")
    );
}

fn settings_page() -> Screen {
    Screen {
        work: Rect::default(),
        dpi: 96,
        at: None,
    }
}

/// A download that was started and whose result has not come yet.
fn downloading() -> Setup {
    let t = setup();
    t.read(plain());
    t.choose("Ti\u{1ebf}ng Vi\u{1ec7}t");
    t.window().invoke_primary();
    tick();
    assert_eq!(t.view(), ReadView::Downloading);
    t
}

#[test]
fn not_now_reads_again_and_an_unreadable_choice_is_not_saved() {
    let t = setup();
    t.read(plain());
    t.choose("Deutsch");
    t.choose("Ti\u{1ebf}ng Vi\u{1ec7}t");
    assert_eq!(t.view(), ReadView::Offer);
    assert!(t.shows("cap-ocr-language"));
    t.click(ReadWindow::invoke_secondary);
    assert_eq!(t.window().get_text(), "words in de-DE");
    assert_eq!(*t.remembered.borrow(), ["de-DE"]);
}

#[test]
fn not_now_on_the_settings_offer_closes() {
    let t = setup();
    t.reading.offer(settings_page());
    t.click(ReadWindow::invoke_secondary);
    assert!(t.reading.window().is_none());
}

#[test]
fn a_download_goes_on_when_the_panel_closes_and_comes_back_to_its_progress() {
    let t = downloading();
    t.reading.close();
    assert!(!t.fake.state().cancels.last().expect("asked").is_cancelled());
    t.reading.offer(settings_page());
    assert_eq!(t.view(), ReadView::Downloading);
    t.reading.offer(settings_page());
    assert_eq!(t.view(), ReadView::Downloading);
    settle();
    assert_eq!(t.calls(), ["windows en-US", "install"]);
    assert!(t.note().starts_with("Ti\u{1ebf}ng Vi\u{1ec7}t is ready."));
    assert_eq!(t.changed.get(), 1);
    assert_eq!(*t.remembered.borrow(), ["vi"], "asked for from a capture");
}

#[test]
fn a_new_capture_leaves_the_download_running_and_shows_it_where_it_is_wanted() {
    let t = downloading();
    t.reading.read(plain(), None);
    assert!(!t.fake.state().cancels[1].is_cancelled());
    let answer = Answer {
        flat: None,
        listing: Listing::default(),
        outcome: Outcome::Offer(OfferKind::Tesseract { size: 16_282_164 }),
    };
    t.reading.0.answered(t.reading.0.jobs.get(), answer);
    assert_eq!(t.view(), ReadView::Downloading);
    settle();
    assert_eq!(t.window().get_text(), "Ti\u{1ebf}ng Vi\u{1ec7}t");
}

#[test]
fn cancel_ends_a_download() {
    let t = downloading();
    t.window().invoke_secondary();
    tick();
    assert!(t.fake.state().cancels.last().expect("asked").is_cancelled());
}

#[test]
fn off_ends_a_download() {
    let t = downloading();
    drop(t.reading);
    assert!(t.fake.state().cancels.last().expect("asked").is_cancelled());
}

#[test]
fn a_failure_with_no_panel_is_said_at_the_next_one() {
    let t = setup();
    t.fake.state().install_error = Some(|| InstallError::DiskFull);
    t.read(plain());
    t.choose("Ti\u{1ebf}ng Vi\u{1ec7}t");
    t.window().invoke_primary();
    tick();
    t.reading.close();
    settle();
    t.reading.offer(settings_page());
    assert_eq!(t.view(), ReadView::Message);
    assert!(t.note().contains("disk is full"), "{}", t.note());
    assert_eq!(t.window().get_primary_text(), "Try again");
}

#[test]
fn text_can_be_read_after_a_code() {
    let t = setup();
    t.read(qr("https://example.org/menu"));
    assert_eq!(t.window().get_secondary_text(), "Read text instead");
    t.click(ReadWindow::invoke_secondary);
    assert_eq!(t.view(), ReadView::Text);
    assert_eq!(t.window().get_text(), "words in en-US");
}

#[test]
fn hidden_characters_in_a_code_are_shown_and_copied_as_they_are() {
    let t = setup();
    t.read(qr("https://example.org/\u{202e}gpj.exe"));
    let code = t.window().get_codes().row_data(0).expect("one");
    assert_eq!(code.shown, "https://example.org/[U+202E]gpj.exe");
    assert!(!code.link);
    t.click(|w| w.invoke_copy_code(0));
    assert_eq!(
        *t.clicks.0.borrow(),
        ["copy https://example.org/\u{202e}gpj.exe"]
    );
}

#[test]
fn cjk_languages_use_script_specific_windows_fonts_across_every_surface() {
    assert_eq!(panel::script_font("zh-Hans-CN"), "Microsoft YaHei UI");
    assert_eq!(panel::script_font("zh-CN"), "Microsoft YaHei UI");
    assert_eq!(panel::script_font("zh-Hant-HK"), "Microsoft JhengHei UI");
    assert_eq!(panel::script_font("zh-Hant-TW"), "Microsoft JhengHei UI");
    assert_eq!(panel::script_font("ja-JP"), "Yu Gothic UI");
    assert_eq!(panel::script_font("ko-KR"), "Malgun Gothic");
    assert_eq!(panel::script_font("en-US"), "");
    assert_eq!(panel::script_font("vi"), "");
    assert_eq!(panel::script_font("ru-RU"), "");

    let t = setup();
    t.read(plain());
    let items = t.items();
    let font_of = |name: &str| {
        items
            .iter()
            .find(|i| i.name == name)
            .unwrap_or_else(|| panic!("{name} missing"))
            .font
            .to_string()
    };
    assert_eq!(
        font_of("\u{4e2d}\u{6587}(\u{7b80}\u{4f53})"),
        "Microsoft YaHei UI"
    );
    assert_eq!(
        font_of("\u{4e2d}\u{6587}(\u{7e41}\u{9ad4}\u{ff0c}\u{9999}\u{6e2f})"),
        "Microsoft JhengHei UI"
    );
    assert_eq!(
        font_of("\u{4e2d}\u{6587}(\u{7e41}\u{9ad4}\u{ff0c}\u{53f0}\u{7063})"),
        "Microsoft JhengHei UI"
    );
    assert_eq!(font_of("\u{65e5}\u{672c}\u{8a9e}"), "Yu Gothic UI");
    assert_eq!(font_of("\u{d55c}\u{ad6d}\u{c5b4}"), "Malgun Gothic");
    assert_eq!(font_of("Ti\u{1ebf}ng Vi\u{1ec7}t"), "");

    // Selecting missing Simplified Chinese sets language_font for closed field, offer, and install.
    t.choose("\u{4e2d}\u{6587}(\u{7b80}\u{4f53})");
    assert_eq!(t.view(), ReadView::Offer);
    assert_eq!(t.window().get_language_font(), "Microsoft YaHei UI");

    t.window().invoke_primary();
    tick();
    assert_eq!(t.view(), ReadView::Downloading);
    assert_eq!(t.window().get_language_font(), "Microsoft YaHei UI");

    settle();
    assert_eq!(t.view(), ReadView::Text);
    assert_eq!(t.window().get_language_font(), "Microsoft YaHei UI");
    assert_eq!(t.window().get_text_font(), "Microsoft YaHei UI");
}

#[test]
fn automatic_with_simplified_chinese_sets_language_and_text_font() {
    let t = setup();
    t.fake.state().windows_languages = vec![
        tt_win::ocr::Language {
            tag: "zh-Hans-CN".to_owned(),
            name: "\u{4e2d}\u{6587}(\u{7b80}\u{4f53})".to_owned(),
            display_name: "Chinese (Simplified)".to_owned(),
        },
        tt_win::ocr::Language {
            tag: "en-US".to_owned(),
            name: "English (United States)".to_owned(),
            display_name: "English (United States)".to_owned(),
        },
    ];
    t.fake.state().user_languages = vec!["zh-Hans-CN".to_owned()];
    t.read(plain());
    assert_eq!(
        t.window().get_language_label(),
        "Automatic (\u{4e2d}\u{6587}(\u{7b80}\u{4f53}))"
    );
    assert_eq!(t.window().get_language_font(), "Microsoft YaHei UI");
    assert_eq!(t.window().get_text_font(), "Microsoft YaHei UI");
    assert_eq!(t.items()[0].font, "Microsoft YaHei UI");
}
