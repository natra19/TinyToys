use std::fs;
use std::path::Path;

use tt_core::Rgb;
use tt_core::capture::document::{Colour, HideStyle, Shape, Style, Width};
use tt_core::capture::names::Stamp;
use tt_core::capture::stitch::{Doubt, Mark};
use tt_core::capture::{Picture, Rect};

use super::*;
use crate::shot::Place;

fn appearance() -> Appearance {
    Appearance {
        dark: false,
        accent: Rgb(0, 95, 184),
        high_contrast: None,
    }
}

fn shot(width: u32, height: u32) -> Shot {
    let picture = Picture::new(width, height, vec![200; (width * height * 4) as usize])
        .expect("size matches");
    let stamp = Stamp {
        year: 2026,
        month: 12,
        day: 29,
        hour: 14,
        minute: 20,
        second: 5,
    };
    let place = Place {
        work: Rect::default(),
        dpi: 96,
    };
    Shot::new(picture, stamp, place).expect("a picture")
}

mod library;

struct Setup {
    after: After,
    folder: tempfile::TempDir,
}

fn setup(change: impl FnOnce(&mut Options)) -> Setup {
    i_slint_backend_testing::init_no_event_loop();
    let folder = tempfile::tempdir().expect("a folder");
    let mut options = Options {
        screenshots_folder: folder.path().join("shots").display().to_string(),
        recordings_folder: folder.path().join("videos").display().to_string(),
        show_card: true,
        auto_save: false,
        temp: folder.path().join("temp"),
        ocr_language: String::new(),
        ocr_root: folder.path().join("ocr"),
    };
    change(&mut options);
    Setup {
        after: After::new(options, appearance()),
        folder,
    }
}

impl Setup {
    fn finish(&self, shot: Shot, finish: Finish) {
        self.after.finish(shot, finish);
        worker::pump();
    }

    fn headline(&self) -> Option<String> {
        let card = self.after.0.card.borrow();
        card.as_ref()
            .map(|card| card.window().get_headline().to_string())
    }

    fn error(&self) -> String {
        let card = self.after.0.card.borrow();
        card.as_ref()
            .map(|card| card.window().get_error().to_string())
            .unwrap_or_default()
    }

    fn files(&self) -> Vec<String> {
        names(&self.folder.path().join("shots"))
    }

    fn card_event(&self, event: CardEvent) {
        self.after.0.card_event(event);
        worker::pump();
    }
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .map(|entries| {
            entries
                .filter_map(|e| Some(e.ok()?.file_name().to_string_lossy().into_owned()))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

fn pixels(path: &Path) -> (u32, u32, Vec<u8>) {
    let file = std::io::BufReader::new(fs::File::open(path).expect("the file"));
    let mut reader = png::Decoder::new(file).read_info().expect("a PNG");
    let mut out = vec![0; reader.output_buffer_size().expect("size")];
    let info = reader.next_frame(&mut out).expect("pixels");
    (info.width, info.height, out)
}

#[test]
fn copy_shows_the_card_and_writes_no_file() {
    let t = setup(|_| {});
    t.finish(shot(40, 30), Finish::Copy);
    assert_eq!(t.headline().as_deref(), Some("Copied"));
    assert!(t.files().is_empty());
}

#[test]
fn a_new_capture_replaces_the_card() {
    let t = setup(|_| {});
    t.finish(shot(40, 30), Finish::Copy);
    let first = Rc::downgrade(t.after.0.last.borrow().as_ref().expect("held"));
    t.finish(shot(50, 30), Finish::Save);
    assert_eq!(t.headline().as_deref(), Some("Saved"));
    assert!(first.upgrade().is_none(), "the first capture is freed");
}

#[test]
fn save_names_the_file_and_saving_again_replaces_it() {
    let t = setup(|_| {});
    t.finish(shot(40, 30), Finish::Save);
    t.card_event(CardEvent::Save);
    assert_eq!(t.files(), ["Screenshot 2026-12-29 14-20-05.png"]);
    t.finish(shot(40, 30), Finish::Save);
    assert_eq!(t.files().len(), 2, "another capture does not replace it");
}

#[test]
fn auto_save_saves_when_the_capture_is_finished() {
    let t = setup(|o| o.auto_save = true);
    assert!(t.files().is_empty());
    t.finish(shot(40, 30), Finish::Copy);
    assert_eq!(t.files().len(), 1);
    assert_eq!(t.headline().as_deref(), Some("Copied"));
}

#[test]
fn a_folder_that_cannot_be_written_shows_the_card_even_when_it_is_off() {
    let t = setup(|o| {
        o.show_card = false;
        o.auto_save = true;
    });
    // a file where the folder should be
    fs::write(t.folder.path().join("shots"), b"x").expect("written");
    t.finish(shot(40, 30), Finish::Copy);
    assert_eq!(t.headline().as_deref(), Some("Not saved"));
    assert_eq!(
        t.error(),
        "Not saved: can’t write to that folder. The picture is still on the clipboard."
    );
    let card = t.after.0.card.borrow();
    assert!(card.as_ref().expect("card").window().get_save_failed());
}

#[test]
fn with_the_card_off_open_card_brings_it() {
    let t = setup(|o| o.show_card = false);
    t.finish(shot(40, 30), Finish::Copy);
    assert_eq!(t.headline(), None);
    t.after.open_card();
    assert_eq!(t.headline().as_deref(), Some("Copied"));
    t.card_event(CardEvent::Dismiss);
    assert_eq!(t.headline(), None);
    t.after.open_card();
    assert!(t.headline().is_some(), "dismissing keeps the capture");
}

#[test]
fn drawings_are_in_the_file() {
    let t = setup(|_| {});
    let mut shot = shot(40, 30);
    let style = Style {
        colour: Colour::Red,
        width: Width::Medium,
        ..Style::default()
    };
    shot.document
        .add(
            Shape::Hide {
                area: Rect::from_edges(0, 0, 10, 10),
                style: HideStyle::Solid,
            },
            style,
        )
        .expect("added");
    assert!(shot.document.set_crop(Rect::from_edges(0, 0, 20, 15)));
    t.finish(shot, Finish::Save);
    let (width, height, rgba) = pixels(&t.folder.path().join("shots").join(&t.files()[0]));
    assert_eq!((width, height), (20, 15));
    assert_eq!(rgba[..4], [0x11, 0x14, 0x18, 255]);
    assert_eq!(rgba[rgba.len() - 4..], [200, 200, 200, 200]);
}

#[test]
fn preview_opens_once_and_copies_from_it() {
    let t = setup(|_| {});
    let mut long = shot(300, 2000);
    long.long = true;
    long.marks = vec![Mark {
        top: 500,
        bottom: 532,
        doubt: Doubt::AfterLoss,
    }];
    t.finish(long, Finish::Preview);
    assert_eq!(t.headline(), None);
    let held = t.after.0.last.borrow().clone().expect("held");
    t.after.0.open_preview(&held);
    {
        let preview = t.after.0.preview.borrow();
        let window = preview.as_ref().expect("open").0.window();
        assert_eq!(window.get_window_title(), "Scrolling capture");
        assert_eq!(window.get_check_text(), "Check 1 place");
        assert_eq!(window.get_size_text(), "300 × 2,000");
        assert!(window.get_file_text().starts_with("PNG, about "));
    }
    t.after.0.preview_event(PreviewEvent::Copy);
    worker::pump();
    let preview = t.after.0.preview.borrow();
    assert_eq!(
        preview.as_ref().expect("open").0.window().get_status(),
        "Copied to the clipboard"
    );
}

impl Setup {
    fn preview<T>(&self, read: impl FnOnce(&Preview) -> T) -> T {
        let preview = self.after.0.preview.borrow();
        read(&preview.as_ref().expect("open").0)
    }

    fn preview_event(&self, event: PreviewEvent) {
        self.after.0.preview_event(event);
        worker::pump();
    }

    /// A box drawn in the preview.
    fn draw_box(&self) {
        self.preview(|preview| {
            preview.window().invoke_act("tool-box".into());
            let canvas = preview.window().get_canvas_width();
            assert!(canvas > 400.0, "laid out: {canvas}");
            preview.window().invoke_pointer(0, canvas / 2.0, 60.0);
            preview
                .window()
                .invoke_pointer(2, canvas / 2.0 + 60.0, 120.0);
        });
    }
}

/// The preview of a fresh capture with a canvas of a known size.
fn previewing() -> Setup {
    let t = setup(|_| {});
    t.finish(shot(400, 300), Finish::Preview);
    t.preview(|preview| {
        preview.window().show().expect("shown");
        preview
            .window()
            .window()
            .set_size(slint::PhysicalSize::new(900, 650));
        preview.refresh();
    });
    t
}

#[test]
fn closing_with_drawings_no_output_has_asks_first() {
    let t = previewing();
    assert!(!t.preview(Preview::is_unsaved));
    t.draw_box();
    assert!(t.preview(Preview::is_unsaved), "a box was drawn");
    t.preview(|preview| {
        preview.close();
        assert!(preview.window().get_confirm());
    });
    // saving it takes the question away, and the file holds the box
    t.preview_event(PreviewEvent::Save);
    assert!(!t.preview(Preview::is_unsaved));
    let (_, _, rgba) = pixels(&t.folder.path().join("shots").join(&t.files()[0]));
    assert!(rgba.chunks(4).any(|p| p[..3] == [0xFF, 0x29, 0x4B]));
}

#[test]
fn discarding_gives_up_only_what_no_output_has() {
    let t = previewing();
    let held = t.after.0.last.borrow().clone().expect("held");
    t.draw_box();
    t.preview_event(PreviewEvent::Copy);
    let copied = held.borrow().shot.document.annotations().len();
    assert_eq!(copied, 1);
    t.draw_box();
    t.preview_event(PreviewEvent::Discard);
    assert!(t.after.0.preview.borrow().is_none());
    assert_eq!(held.borrow().shot.document.annotations().len(), 1);
}

#[test]
fn drawings_from_the_overlay_are_asked_about_until_they_are_out() {
    let t = setup(|_| {});
    let mut drawn = shot(40, 30);
    let style = Style {
        colour: Colour::Red,
        width: Width::Medium,
        ..Style::default()
    };
    drawn
        .document
        .add(Shape::Box(Rect::from_edges(2, 2, 30, 20)), style)
        .expect("added");
    t.finish(drawn, Finish::Preview);
    assert!(t.preview(Preview::is_unsaved));
    t.preview_event(PreviewEvent::Copy);
    assert!(!t.preview(Preview::is_unsaved));
}

#[test]
fn what_is_asked_while_an_output_is_made_is_done_after_it() {
    let t = setup(|_| {});
    // not pumped: the copy is still being made
    t.after.finish(shot(40, 30), Finish::Copy);
    t.after.0.card_event(CardEvent::Save);
    t.after.0.card_event(CardEvent::Copy);
    let held = t.after.0.last.borrow().clone().expect("held");
    {
        let held = held.borrow();
        let queued = held.queued.as_ref().expect("remembered");
        assert!(queued.copy, "both are kept");
        assert!(matches!(queued.save, SaveTo::Folder { .. }));
    }
    assert!(t.files().is_empty());
    worker::pump();
    assert_eq!(t.files().len(), 1);
    assert!(held.borrow().queued.is_none() && !held.borrow().busy);
    assert_eq!(t.headline().as_deref(), Some("Copied"));
}

#[test]
fn off_closes_everything_and_frees_the_pictures() {
    let t = setup(|_| {});
    t.finish(shot(40, 30), Finish::Preview);
    t.after.open_card();
    let held = Rc::downgrade(t.after.0.last.borrow().as_ref().expect("held"));
    let base = std::sync::Arc::downgrade(&held.upgrade().expect("held").borrow().shot.base);
    drop(t.after);
    assert!(held.upgrade().is_none());
    assert_eq!(base.strong_count(), 0);
}

#[test]
fn a_thumbnail_keeps_the_top_of_a_long_picture() {
    let long = shot(100, 3000);
    let small = resample::thumbnail(&long.base, 254, 142).expect("made");
    assert_eq!((small.width(), small.height()), (100, 142));
    let wide = shot(1000, 100);
    let small = resample::thumbnail(&wide.base, 254, 142).expect("made");
    assert_eq!((small.width(), small.height()), (254, 25));
}

#[test]
fn a_copy_without_memory_is_reported_as_such() {
    let report = jobs::run(jobs::Job {
        shot: shot(40, 30),
        copy: Some(|_| {
            let full = std::io::ErrorKind::OutOfMemory.into();
            Err(tt_win::image_clip::CopyError::Encode(full))
        }),
        save: SaveTo::Nowhere,
        thumbnail: (20, 20),
    });
    assert_eq!(report.copy, Some(Err(jobs::Failure::Memory)));
}

#[test]
fn the_card_of_a_long_picture_offers_preview() {
    let t = setup(|_| {});
    for long in [false, true] {
        let mut taken = shot(40, 900);
        taken.long = long;
        t.finish(taken, Finish::Copy);
        let card = t.after.0.card.borrow();
        assert_eq!(card.as_ref().expect("a card").window().get_long(), long);
    }
}

#[test]
fn outputs_of_the_preview_have_the_resized_picture() {
    let t = previewing();
    t.preview(|preview| {
        preview.window().invoke_act("tool-resize".into());
        preview.window().invoke_resize_percent(50);
        preview.window().invoke_resize_apply();
    });
    assert!(t.preview(Preview::is_unsaved), "a new size is a change");
    t.preview_event(PreviewEvent::Save);
    assert!(!t.preview(Preview::is_unsaved));
    let (width, height, _) = pixels(&t.folder.path().join("shots").join(&t.files()[0]));
    assert_eq!((width, height), (200, 150));
    let held = t.after.0.last.borrow().clone().expect("held");
    assert_eq!(held.borrow_mut().face().size, "200 \u{d7} 150");
    let shot = held.borrow().shot.clone();
    let flat = jobs::flattened(&shot).expect("flattened");
    assert_eq!((flat.width(), flat.height()), (200, 150));
}

#[test]
fn clicking_the_card_picture_opens_the_edit_window_and_enter_works_on_focus() {
    use i_slint_backend_testing::{AccessibleRole, ElementQuery};

    let t = setup(|_| {});
    t.finish(shot(120, 80), Finish::Copy);
    let card_window = {
        let card = t.after.0.card.borrow();
        card.as_ref().expect("card").window().as_weak()
    };
    let window = card_window.upgrade().expect("window");
    let picture = ElementQuery::from_root(&window)
        .match_predicate(|e| e.accessible_id().as_deref() == Some("cap-card-picture"))
        .find_first()
        .expect("card picture button");
    assert_eq!(picture.accessible_role(), Some(AccessibleRole::Button));
    assert_eq!(picture.accessible_description().as_deref(), Some("Edit"));
    picture.invoke_accessible_default_action();
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(1));
    worker::pump();
    assert!(
        t.after.0.card.borrow().is_none(),
        "card closed when edit window opened"
    );
    assert!(
        t.after.0.preview.borrow().is_some(),
        "edit window opened by clicking the card picture"
    );
}

#[test]
fn recording_card_picture_opens_trim_only_for_mp4() {
    use i_slint_backend_testing::{AccessibleRole, ElementQuery};
    use std::cell::Cell;

    i_slint_backend_testing::init_no_event_loop();
    let window = crate::ui::RecordCardWindow::new().expect("record card");
    let trimmed = Rc::new(Cell::new(false));
    let flag = Rc::clone(&trimmed);
    window.on_trim(move || flag.set(true));

    // GIF: not trimmable -> no Trim picture button
    window.set_trimmable(false);
    assert!(
        ElementQuery::from_root(&window)
            .match_predicate(|e| e.accessible_id().as_deref() == Some("rec-card-picture"))
            .find_first()
            .is_none()
    );

    // MP4: trimmable -> picture button opens Trim
    window.set_trimmable(true);
    let picture = ElementQuery::from_root(&window)
        .match_predicate(|e| e.accessible_id().as_deref() == Some("rec-card-picture"))
        .find_first()
        .expect("trim picture button");
    assert_eq!(picture.accessible_role(), Some(AccessibleRole::Button));
    assert_eq!(picture.accessible_description().as_deref(), Some("Trim"));
    picture.invoke_accessible_default_action();
    assert!(trimmed.get());
}

mod pins;

#[test]
fn a_card_picture_made_without_a_job_shows_nothing_hidden() {
    i_slint_backend_testing::init_no_event_loop();
    let mut shot = shot(120, 80);
    let everything = shot.document.picture();
    shot.document
        .add(
            Shape::Hide {
                area: everything,
                style: HideStyle::Solid,
            },
            Style::default(),
        )
        .expect("hide");
    let mut held = Held::new(shot);
    assert!(held.thumbnail.is_none(), "no job has made one");
    let picture = held.face().thumbnail;
    let pixels = picture.to_rgba8().expect("pixels");
    // the base is light grey throughout; the middle of the card picture must be the cover
    let middle =
        pixels.as_slice()[(pixels.width() * (pixels.height() / 2) + pixels.width() / 2) as usize];
    assert!(
        middle.r < 40 && middle.g < 40 && middle.b < 40,
        "{middle:?}"
    );
}

#[test]
fn clicking_settings_in_preview_opens_screen_capture_settings_and_keeps_unsaved_edits() {
    use i_slint_backend_testing::{AccessibleRole, ElementQuery};
    use tt_core::{AppHost, AppPaths, Environment, ModuleContext, ModuleId, Notice, SettingsEdit};

    #[derive(Default)]
    struct SettingsHost(RefCell<Vec<ModuleId>>);
    impl AppHost for SettingsHost {
        fn show_notice(&self, _: ModuleId, _: Notice) {}
        fn refresh_status(&self) {}
        fn open_settings(&self, page: ModuleId) {
            self.0.borrow_mut().push(page);
        }
        fn edit_settings(&self, _: SettingsEdit) {}
        fn report_failure(&self, _: ModuleId) {}
        fn appearance(&self) -> Appearance {
            appearance()
        }
        fn play_sounds(&self) -> bool {
            false
        }
    }

    let t = previewing();
    let host = Rc::new(SettingsHost::default());
    let paths = Rc::new(
        AppPaths::resolve(&Environment {
            data_dir: Some("unused".into()),
            ..Environment::default()
        })
        .expect("paths"),
    );
    let ctx = ModuleContext::new(ModuleId::ScreenCapture, host.clone(), paths);
    t.after
        .on_open_settings(move || ctx.open_settings(ModuleId::ScreenCapture));

    t.draw_box();
    assert!(t.preview(Preview::is_unsaved));

    let button = t.preview(|preview| {
        ElementQuery::from_root(preview.window())
            .match_predicate(|e| e.accessible_id().as_deref() == Some("cap-app-settings"))
            .find_first()
            .expect("settings button")
    });
    assert_eq!(button.accessible_role(), Some(AccessibleRole::Button));
    assert_eq!(
        button.accessible_label().as_deref(),
        Some("Screen Capture settings")
    );
    button.invoke_accessible_default_action();
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(1));

    assert_eq!(host.0.borrow().as_slice(), [ModuleId::ScreenCapture]);
    assert!(t.after.0.preview.borrow().is_some(), "editor stays open");
    assert!(t.preview(Preview::is_unsaved), "unsaved edits stay");
    assert_eq!(t.preview(|p| p.document().annotations().len()), 1);
    assert!(t.files().is_empty(), "nothing saved");
}
