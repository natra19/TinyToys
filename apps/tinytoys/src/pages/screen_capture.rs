//! Data and callbacks of the groups in `ui/pages/screen-capture.slint`.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use screen_capture::{TextRecognition, Vietnamese};
use slint::ComponentHandle;
use tt_core::settings::{FrameRate, ScreenCapture};
use tt_core::{AppPaths, ModuleId, Settings};

use super::folder;
use crate::app::App;
use crate::ui::{MainWindow, ScreenCaptureState};

/// In the order of the choice.
const FRAME_RATES: [FrameRate; 2] = [FrameRate::Thirty, FrameRate::Sixty];
/// What an empty folder setting stands for.
const SCREENSHOTS: &str = r"Pictures\TinyToys";
const RECORDINGS: &str = r"Videos\TinyToys";
pub(super) fn wire(window: &MainWindow, app: &Rc<App>) {
    let weak = Rc::downgrade(app);
    window.global::<ScreenCaptureState>().on_capture(move || {
        if let Some(app) = weak.upgrade() {
            app.change(|controller| {
                controller.run_action(ModuleId::ScreenCapture, screen_capture::CAPTURE);
            });
        }
    });
    let weak = Rc::downgrade(app);
    window
        .global::<ScreenCaptureState>()
        .on_open_library(move || {
            if let Some(app) = weak.upgrade() {
                app.change(|controller| {
                    controller.run_action(ModuleId::ScreenCapture, screen_capture::OPEN_LIBRARY);
                });
            }
        });
    let weak = Rc::downgrade(app);
    wire_text(window, move |action| {
        if let Some(app) = weak.upgrade() {
            app.change(move |controller| {
                controller.run_action(ModuleId::ScreenCapture, action);
            });
        }
    });
    wire_opened(window, list_text);
    let weak = Rc::downgrade(app);
    wire_choices(window, move |change| {
        if let Some(app) = weak.upgrade() {
            app.change(move |controller| {
                controller.cancel_recording();
                controller.edit(|settings| change(&mut settings.screen_capture));
            });
        }
    });
}

type Change = Box<dyn FnOnce(&mut ScreenCapture)>;

fn wire_choices(window: &MainWindow, save: impl Fn(Change) + Clone + 'static) {
    let state = window.global::<ScreenCaptureState>();
    let set = save.clone();
    state.on_set_show_card(move |on| set(Box::new(move |s| s.show_card = on)));
    let set = save.clone();
    state.on_set_auto_save(move |on| set(Box::new(move |s| s.auto_save = on)));
    let set = save.clone();
    state.on_set_use_windows_keys(move |on| {
        set(Box::new(move |s| {
            s.use_windows_keys = on;
            s.windows_keys_asked = true;
        }))
    });
    let set = save.clone();
    state.on_choose_frame_rate(move |at| {
        let rate = usize::try_from(at).ok().and_then(|at| FRAME_RATES.get(at));
        if let Some(rate) = rate.copied() {
            set(Box::new(move |s| s.frame_rate = rate));
        }
    });
    let weak = window.as_weak();
    state.on_choose_screenshots_folder(move || {
        folder::choose(&weak, |window, path| {
            let state = window.global::<ScreenCaptureState>();
            state.invoke_screenshots_folder_chosen(path.into());
        });
    });
    let weak = window.as_weak();
    state.on_choose_recordings_folder(move || {
        folder::choose(&weak, |window, path| {
            let state = window.global::<ScreenCaptureState>();
            state.invoke_recordings_folder_chosen(path.into());
        });
    });
    let set = save.clone();
    state.on_screenshots_folder_chosen(move |path| {
        set(Box::new(move |s| s.screenshots_folder = path.into()));
    });
    state.on_recordings_folder_chosen(move |path| {
        save(Box::new(move |s| s.recordings_folder = path.into()));
    });
}

/// The buttons of `Text recognition`: the module owns the download and its threads.
fn wire_text(window: &MainWindow, run: impl Fn(&'static str) + Clone + 'static) {
    let state = window.global::<ScreenCaptureState>();
    let act = run.clone();
    state.on_download_engine(move || act(screen_capture::DOWNLOAD_TEXT_ENGINE));
    let act = run.clone();
    state.on_remove_engine(move || act(screen_capture::REMOVE_TEXT_ENGINE));
    let act = run.clone();
    state.on_open_language_settings(move || act(screen_capture::OPEN_LANGUAGE_SETTINGS));
    state.on_show_licences(move || run(screen_capture::SHOW_TEXT_LICENCES));
}

/// What the `Text recognition` rows say.
fn refresh_text(window: &MainWindow, found: &TextRecognition) {
    let state = window.global::<ScreenCaptureState>();
    let windows = if found.windows.is_empty() {
        "None. Add a language with text recognition in Windows settings.".to_owned()
    } else {
        found.windows.join(", ")
    };
    state.set_ocr_windows(windows.into());
    let note = match found.vietnamese {
        Vietnamese::Windows if found.installed => {
            "Read by Windows. Tesseract is also installed.".to_owned()
        }
        Vietnamese::Windows => "Read by Windows.".to_owned(),
        Vietnamese::Downloaded => {
            "Installed: Tesseract, a third-party build from nuget.org and github.com, checked \
             by its hash."
                .to_owned()
        }
        Vietnamese::Missing => format!(
            "Windows has no reader for it. Tesseract is a third-party build from nuget.org and \
             github.com, about {} MB, checked by its hash.",
            found.download_mb
        ),
    };
    state.set_ocr_vietnamese(note.into());
    state.set_ocr_downloaded(found.installed);
    state.set_ocr_missing(found.vietnamese == Vietnamese::Missing);
    state.set_ocr_download_label(format!("Download ({} MB)", found.download_mb).into());
}

thread_local! {
    /// The engine changes the page has listed.
    static SEEN: Cell<u64> = const { Cell::new(0) };
}

/// Only the newest listing is shown.
static LISTING: AtomicU64 = AtomicU64::new(0);

fn wire_opened(window: &MainWindow, list: impl Fn(&MainWindow) + 'static) {
    let weak = window.as_weak();
    window.global::<ScreenCaptureState>().on_opened(move || {
        if let Some(window) = weak.upgrade() {
            list(&window);
        }
    });
}

/// Lists the readers and the engine off the UI thread: names and sizes only. A test of the
/// page sets its own.
fn list_text(window: &MainWindow) {
    if cfg!(test) {
        return;
    }
    let Some(folder) = local_data() else {
        return;
    };
    let number = LISTING.fetch_add(1, Ordering::Relaxed) + 1;
    let weak = window.as_weak();
    // short and only reads: nothing to stop or join
    let spawned = std::thread::Builder::new()
        .name("tt-ocr-list".to_owned())
        .spawn(move || {
            let found = screen_capture::text_recognition(&folder);
            // fails only when the app is ending
            let _ = weak.upgrade_in_event_loop(move |window| {
                if LISTING.load(Ordering::Relaxed) == number {
                    refresh_text(&window, &found);
                }
            });
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "the text readers were not listed");
    }
}

/// The folder that holds the app's local data.
fn local_data() -> Option<PathBuf> {
    let paths = AppPaths::from_env().ok()?;
    paths.capture_temp_dir().parent().map(Path::to_path_buf)
}

fn shown<'a>(folder: &'a str, default: &'a str) -> &'a str {
    if folder.is_empty() { default } else { folder }
}

pub(super) fn refresh(window: &MainWindow, settings: &Settings) {
    let state = window.global::<ScreenCaptureState>();
    state.set_scrolling_capture(screen_capture::SCROLLING_CAPTURE);
    let settings = &settings.screen_capture;
    state.set_show_card(settings.show_card);
    state.set_auto_save(settings.auto_save);
    state.set_use_windows_keys(settings.use_windows_keys);
    state.set_screenshots_folder(shown(&settings.screenshots_folder, SCREENSHOTS).into());
    state.set_recordings_folder(shown(&settings.recordings_folder, RECORDINGS).into());
    // the engine was installed or removed; opening the page lists it anyway
    let changes = screen_capture::text_engine_changes();
    if SEEN.replace(changes) != changes {
        list_text(window);
    }
    let rate = FRAME_RATES.iter().position(|r| *r == settings.frame_rate);
    state.set_frame_rate(
        rate.and_then(|at| i32::try_from(at).ok())
            .unwrap_or_default(),
    );
}

#[cfg(test)]
mod tests;
