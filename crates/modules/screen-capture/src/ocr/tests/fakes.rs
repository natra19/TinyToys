//! Stand-in engines, clipboard, browser and Windows feature installer. Nothing is downloaded
//! or installed on this PC.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use slint::Model;
use tt_core::Appearance;
use tt_core::Rgb;
use tt_core::capture::names::Stamp;
use tt_core::capture::{Picture, Rect};
use tt_win::ocr::fod::FodError;
use tt_win::ocr::tesseract::{InstallError, RunError};
use tt_win::ocr::{Cancel, Language, OcrError};

use super::super::*;
use crate::output::pump;
use crate::shot::Place;
use crate::ui::{LanguageItem, ReadView, ReadWindow};

pub(super) struct State {
    pub(super) windows_languages: Vec<Language>,
    pub(super) user_languages: Vec<String>,
    pub(super) packaged: bool,
    pub(super) installed: bool,
    pub(super) install_error: Option<fn() -> InstallError>,
    pub(super) fod_error: Option<FodError>,
    pub(super) remove_busy: bool,
    pub(super) windows_error: Option<OcrError>,
    pub(super) engine_error: Option<fn() -> RunError>,
    /// What was asked, in order.
    pub(super) calls: Vec<String>,
    pub(super) cancels: Vec<Cancel>,
    /// The first pixel of what was read last.
    pub(super) pixel: Vec<u8>,
}

impl Default for State {
    fn default() -> Self {
        let lang = |tag: &str, name: &str, display: &str| Language {
            tag: tag.to_owned(),
            name: name.to_owned(),
            display_name: display.to_owned(),
        };
        Self {
            windows_languages: vec![
                lang(
                    "en-US",
                    "English (United States)",
                    "English (United States)",
                ),
                lang("de-DE", "Deutsch", "German"),
            ],
            user_languages: vec!["en-US".to_owned()],
            packaged: false,
            installed: false,
            install_error: None,
            fod_error: None,
            remove_busy: false,
            windows_error: None,
            engine_error: None,
            calls: Vec::new(),
            cancels: Vec::new(),
            pixel: Vec::new(),
        }
    }
}

#[derive(Default)]
pub(super) struct Fake(pub(super) Mutex<State>);

impl Fake {
    pub(super) fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().expect("no test panics while holding it")
    }

    pub(super) fn saw(&self, call: String, picture: &Picture, cancel: &Cancel) {
        let mut state = self.state();
        state.calls.push(call);
        state.cancels.push(cancel.clone());
        state.pixel = picture.bgra()[..4].to_vec();
    }
}

impl Readers for Fake {
    fn languages(&self) -> Vec<Language> {
        self.state().windows_languages.clone()
    }
    fn user_languages(&self) -> Vec<String> {
        self.state().user_languages.clone()
    }
    fn is_packaged(&self) -> bool {
        self.state().packaged
    }
    fn windows_read(
        &self,
        picture: &Picture,
        tag: &str,
        cancel: &Cancel,
    ) -> Result<String, OcrError> {
        self.saw(format!("windows {tag}"), picture, cancel);
        match self.state().windows_error {
            Some(error) => Err(error),
            None => Ok(format!("words in {tag}")),
        }
    }
    fn install_windows_language(&self, tag: &str, cancel: &Cancel) -> Result<(), FodError> {
        let mut state = self.state();
        state.calls.push(format!("install-fod {tag}"));
        state.cancels.push(cancel.clone());
        if let Some(error) = state.fod_error {
            return Err(error);
        }
        if let Some(entry) = tt_win::ocr::catalog::lookup(tag) {
            state.windows_languages.push(Language {
                tag: entry.tag.to_owned(),
                name: entry.native_name.to_owned(),
                display_name: entry.english_name.to_owned(),
            });
        }
        Ok(())
    }
    fn installed(&self) -> bool {
        self.state().installed
    }
    fn download_size(&self) -> u64 {
        16_282_164
    }
    fn install(
        &self,
        cancel: &Cancel,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), InstallError> {
        let mut state = self.state();
        state.calls.push("install".to_owned());
        state.cancels.push(cancel.clone());
        progress(8_000_000, 16_282_164);
        if let Some(error) = state.install_error {
            return Err(error());
        }
        state.installed = true;
        Ok(())
    }
    fn engine_read(&self, picture: &Picture, cancel: &Cancel) -> Result<String, RunError> {
        self.saw("tesseract".to_owned(), picture, cancel);
        match self.state().engine_error {
            Some(error) => Err(error()),
            None => Ok("Ti\u{1ebf}ng Vi\u{1ec7}t".to_owned()),
        }
    }
    fn remove(&self) -> Result<(), InstallError> {
        let mut state = self.state();
        state.calls.push("remove".to_owned());
        if state.remove_busy {
            return Err(InstallError::Busy);
        }
        state.installed = false;
        Ok(())
    }
}

/// What reached the clipboard, browser and Windows Settings.
#[derive(Default)]
pub(super) struct Clicks(pub(super) RefCell<Vec<String>>);

impl Hands for Clicks {
    fn copy(&self, text: &str) -> bool {
        self.0.borrow_mut().push(format!("copy {text}"));
        true
    }
    fn open_link(&self, url: &str) -> bool {
        self.0.borrow_mut().push(format!("open {url}"));
        true
    }
    fn open_language_settings(&self) -> bool {
        self.0
            .borrow_mut()
            .push("open-language-settings".to_owned());
        true
    }
}

pub(super) struct Setup {
    pub(super) reading: Reading,
    pub(super) fake: Arc<Fake>,
    pub(super) clicks: Rc<Clicks>,
    pub(super) remembered: Rc<RefCell<Vec<String>>>,
    pub(super) changed: Rc<std::cell::Cell<u32>>,
    pub(super) folder: tempfile::TempDir,
}

pub(super) fn setup() -> Setup {
    i_slint_backend_testing::init_no_event_loop();
    let folder = tempfile::tempdir().expect("a folder");
    let appearance = Appearance {
        dark: false,
        accent: Rgb(0, 95, 184),
        high_contrast: None,
    };
    let reading = Reading::new(folder.path().join("ocr"), appearance);
    let fake = Arc::new(Fake::default());
    let clicks = Rc::new(Clicks::default());
    reading.replace(fake.clone(), clicks.clone());
    let remembered: Rc<RefCell<Vec<String>>> = Rc::default();
    let changed = Rc::new(std::cell::Cell::new(0));
    let (languages, count) = (remembered.clone(), changed.clone());
    reading.set_hooks(Hooks {
        remember: Rc::new(move |tag| languages.borrow_mut().push(tag)),
        changed: Rc::new(move || count.set(count.get() + 1)),
    });
    Setup {
        reading,
        fake,
        clicks,
        remembered,
        changed,
        folder,
    }
}

pub(super) fn shot(picture: Picture) -> Shot {
    let stamp = Stamp {
        year: 2026,
        month: 12,
        day: 30,
        hour: 9,
        minute: 0,
        second: 0,
    };
    let place = Place {
        work: Rect::default(),
        dpi: 96,
    };
    Shot::new(picture, stamp, place).expect("a picture")
}

pub(super) fn plain() -> Shot {
    shot(Picture::new(60, 40, vec![255; 60 * 40 * 4]).expect("size"))
}

/// A picture with a QR code of `content`, four pixels a module.
pub(super) fn qr(content: &str) -> Shot {
    let code = qrcode::QrCode::new(content).expect("encodable");
    let (side, colours) = (code.width(), code.to_colors());
    let pixels = (side + 8) * 4;
    let mut bgra = vec![255; pixels * pixels * 4];
    for (index, colour) in colours.iter().enumerate() {
        if *colour != qrcode::Color::Dark {
            continue;
        }
        let (column, row) = (index % side + 4, index / side + 4);
        for y in row * 4..row * 4 + 4 {
            for x in column * 4..column * 4 + 4 {
                bgra[(y * pixels + x) * 4..][..3].copy_from_slice(&[0, 0, 0]);
            }
        }
    }
    shot(Picture::new(pixels as u32, pixels as u32, bgra).expect("size"))
}

/// Runs the clicks that wait for a timer; results stay on their way.
pub(super) fn tick() {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
}

/// Runs what the workers made and the clicks that wait for a timer.
pub(super) fn settle() {
    for _ in 0..3 {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
        pump();
    }
}

impl Setup {
    pub(super) fn read(&self, shot: Shot) {
        self.reading.read(shot, None);
        settle();
    }

    pub(super) fn window(&self) -> ReadWindow {
        let window = self.reading.window().expect("a panel");
        window.upgrade().expect("on screen")
    }

    pub(super) fn view(&self) -> ReadView {
        self.window().get_view()
    }

    pub(super) fn note(&self) -> String {
        self.window().get_note().into()
    }

    pub(super) fn items(&self) -> Vec<LanguageItem> {
        self.window().get_language_items().iter().collect()
    }

    pub(super) fn choose(&self, name_prefix: &str) {
        let item = self
            .items()
            .into_iter()
            .find(|l| l.name.starts_with(name_prefix))
            .unwrap_or_else(|| panic!("language starting with {name_prefix:?} not listed"));
        self.window().invoke_pick_language(item.index);
        settle();
    }

    pub(super) fn search(&self, query: &str) {
        self.window().invoke_search_changed(query.into());
        settle();
    }

    pub(super) fn shows(&self, id: &str) -> bool {
        let wanted = id.to_owned();
        i_slint_backend_testing::ElementQuery::from_root(&self.window())
            .match_predicate(move |e| e.accessible_id().is_some_and(|i| i == wanted.as_str()))
            .find_first()
            .is_some()
    }

    pub(super) fn click(&self, click: impl FnOnce(&ReadWindow)) {
        click(&self.window());
        settle();
    }

    pub(super) fn calls(&self) -> Vec<String> {
        self.fake.state().calls.clone()
    }
}
