//! The panel's window: what it shows, where it is, and what the user asks of it.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::platform::windows::WindowExtWindows;
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{CloseRequestResponse, ComponentHandle, ModelRc, PhysicalPosition, Timer, VecModel};
use tt_core::Appearance;
use tt_core::capture::{Picture, Rect};
use tt_ui::{ToolWindow, apply_theme, create_tool_window, release_modifiers};
use tt_win::focus::Target;
use tt_win::ocr::Cancel;
use tt_win::window_style::{
    Point as WinPoint, exclude_from_capture, monitor_at, set_tool_window, set_topmost,
};

use super::job::{Answer, Listing, OfferKind, Outcome, matches_query};
use super::texts;
use crate::native::OnScreen;
use crate::shot::Shot;
use crate::ui::{LanguageItem, ReadCode, ReadView, ReadWindow, Tokens};

/// Windows UI font family needed for a language's script when the default Segoe UI Variable
/// fallback (which prefers Japanese Yu Gothic for CJK) lacks glyphs such as Simplified `简`.
/// Empty means the default UI/monospace font covers the script.
pub(crate) fn script_font(tag: &str) -> &'static str {
    let canonical = tt_win::ocr::catalog::canonical_tag(tag);
    if canonical.eq_ignore_ascii_case("zh-Hans-CN")
        || canonical.to_ascii_lowercase().starts_with("zh-hans")
        || canonical.eq_ignore_ascii_case("zh-SG")
    {
        "Microsoft YaHei UI"
    } else if canonical.eq_ignore_ascii_case("zh-Hant-HK")
        || canonical.eq_ignore_ascii_case("zh-Hant-TW")
        || canonical.to_ascii_lowercase().starts_with("zh-hant")
        || canonical.eq_ignore_ascii_case("zh-MO")
    {
        "Microsoft JhengHei UI"
    } else if canonical
        .split('-')
        .next()
        .is_some_and(|p| p.eq_ignore_ascii_case("ja"))
    {
        "Yu Gothic UI"
    } else if canonical
        .split('-')
        .next()
        .is_some_and(|p| p.eq_ignore_ascii_case("ko"))
    {
        "Malgun Gothic"
    } else {
        ""
    }
}

/// Font family for the recognised text box: follows the active language's CJK script, and also
/// switches when recognised text itself contains CJK characters while a non-CJK tag was active.
fn text_font_for(tag: &str, text: &str) -> &'static str {
    let by_tag = script_font(tag);
    if !by_tag.is_empty() {
        return by_tag;
    }
    let mut has_han = false;
    for ch in text.chars() {
        match ch as u32 {
            // Hangul Jamo / Syllables
            0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => return "Malgun Gothic",
            // Hiragana / Katakana
            0x3040..=0x30FF | 0x31F0..=0x31FF => return "Yu Gothic UI",
            // CJK Unified Ideographs + Extensions
            0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF => has_han = true,
            _ => {}
        }
    }
    if has_han { "Microsoft YaHei UI" } else { "" }
}

/// Logical width, gap to the picture and margin in the work area.
const WIDTH: f32 = 440.0;
const GAP: f32 = 8.0;
/// Default and minimum logical height of the language picker scroll area.
const DEFAULT_PICKER_MAX: f32 = 216.0;
const MIN_PICKER_MAX: f32 = 64.0;
/// Default and minimum logical height of the recognised text box.
const DEFAULT_TEXT_HEIGHT: f32 = 160.0;
const MIN_TEXT_HEIGHT: f32 = 72.0;

/// Where the panel goes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Screen {
    pub work: Rect,
    pub dpi: u32,
    /// Where the picture was; `None` puts the panel in the middle.
    pub at: Option<Rect>,
}

pub(crate) enum Event {
    Close,
    Language(usize),
    Search(String),
    Primary,
    CancelDownload,
    NotNow,
    OpenSettings,
    ReadText,
    UseEnglish,
    Copy(String),
    Open(String),
}

pub(crate) struct Panel {
    window: OnScreen<ReadWindow>,
    screen: Rc<Cell<Screen>>,
    /// Set once the user drags the panel; later updates clamp rather than resetting to `screen.at`.
    moved: Rc<Cell<bool>>,
    /// What is read; none for the download by itself.
    pub source: Option<Shot>,
    /// Its flattened picture, once made.
    pub flat: Option<Arc<Picture>>,
    pub listing: Listing,
    /// Current offer, if any.
    pub offer: Option<OfferKind>,
    /// The job whose answer is waited for.
    pub job: u64,
    pub cancel: Cancel,
    /// Where the keyboard goes back to.
    previous: Option<Target>,
}

impl Panel {
    pub(crate) fn new(
        source: Option<Shot>,
        screen: Screen,
        appearance: &Appearance,
        events: impl Fn(Event) + 'static,
    ) -> Result<Self, slint::PlatformError> {
        let window = create_tool_window(ToolWindow::Active, ReadWindow::new)?;
        apply_theme!(&window, appearance);
        let screen_state = Rc::new(Cell::new(screen));
        let moved = Rc::new(Cell::new(false));
        let panel = Self {
            window: OnScreen(window),
            screen: Rc::clone(&screen_state),
            moved: Rc::clone(&moved),
            source,
            flat: None,
            listing: Listing::default(),
            offer: None,
            job: 0,
            cancel: Cancel::new(),
            previous: Target::foreground(),
        };
        wire(
            &panel.window,
            Rc::new(events),
            Rc::clone(&screen_state),
            Rc::clone(&moved),
        );
        fit_and_place(&panel.window, screen_state.get(), moved.get());
        panel.window.show()?;
        panel.window.invoke_grab_focus();
        crate::native::when_made(&*panel.window, move |window, handle| {
            for result in [set_tool_window(handle), set_topmost(handle, true)] {
                if let Err(error) = result {
                    tracing::warn!(%error, "the reading panel was not styled");
                }
            }
            if let Err(error) = exclude_from_capture(handle) {
                tracing::debug!(%error, "the reading panel shows in captures");
            }
            window
                .window()
                .with_winit_window(|native| native.set_skip_taskbar(true));
            fit_and_place(window, screen_state.get(), moved.get());
            // not winit's `focus_window`: it injects an Alt press that can stay down
            if !Target::from_window(handle).is_some_and(|target| target.activate()) {
                tracing::debug!("the reading panel did not get the keyboard");
            }
            window.invoke_grab_focus();
        });
        Ok(panel)
    }

    #[cfg(test)]
    pub(crate) fn weak(&self) -> slint::Weak<ReadWindow> {
        self.window.as_weak()
    }

    #[cfg(test)]
    pub(crate) fn fit_for_screen(&self) {
        fit_and_place(&self.window, self.screen.get(), self.moved.get());
    }

    pub(crate) fn set_theme(&self, appearance: &Appearance) {
        apply_theme!(&*self.window, appearance);
    }

    pub(crate) fn set_note(&self, note: &str, error: bool) {
        self.window.set_note(note.into());
        self.window.set_error(error);
    }

    /// Back to nothing but the header, the controls and one line.
    fn clear(&self, view: ReadView) {
        let window = &*self.window;
        window.set_view(view);
        window.set_heading("".into());
        window.set_body("".into());
        window.set_indeterminate(false);
        window.set_primary_text("".into());
        window.set_secondary_text("".into());
        window.set_codes(ModelRc::new(VecModel::<ReadCode>::default()));
        self.set_note("", false);
        self.keep_inside();
    }

    pub(crate) fn show_working(&self) {
        self.clear(ReadView::Working);
        self.set_note("Reading\u{2026}", false);
    }

    pub(crate) fn show_message(&mut self, message: &str, error: bool) {
        self.clear(ReadView::Message);
        self.set_note(message, error);
        self.window.invoke_grab_focus();
    }

    pub(crate) fn show_offer(&mut self, offer: OfferKind) {
        self.offer = Some(offer.clone());
        self.clear(ReadView::Offer);
        let window = &*self.window;
        match offer {
            OfferKind::Tesseract { size } => {
                window.set_language_font("".into());
                window.set_heading(texts::OFFER_TITLE.into());
                window.set_body(texts::offer_body(size).into());
                window.set_primary_text(format!("Download ({} MB)", texts::megabytes(size)).into());
                window.set_secondary_text("Not now".into());
            }
            OfferKind::Windows {
                tag,
                name,
                english_name,
                capability,
                packaged,
            } => {
                window.set_language_font(script_font(&tag).into());
                window.set_heading(texts::windows_offer_title(&name, packaged).into());
                window.set_body(
                    texts::windows_offer_body(&name, &english_name, capability, packaged).into(),
                );
                window.set_primary_text(if packaged {
                    "Open Windows Settings".into()
                } else {
                    "Download".into()
                });
                window.set_secondary_text("Not now".into());
            }
        }
        window.invoke_grab_focus();
    }

    pub(crate) fn show_downloading_tesseract(&mut self, total: u64) {
        self.clear(ReadView::Downloading);
        self.window.set_language_font("".into());
        self.window
            .set_heading("Downloading Ti\u{1ebf}ng Vi\u{1ec7}t".into());
        self.window.set_body(texts::DOWNLOAD_GOES_ON.into());
        self.window.set_indeterminate(false);
        self.window.set_secondary_text("Cancel".into());
        self.show_progress(0, total);
        self.window.invoke_grab_focus();
    }

    pub(crate) fn show_downloading_windows(&mut self, tag: &str, name: &str) {
        self.clear(ReadView::Downloading);
        self.window.set_language_font(script_font(tag).into());
        self.window.set_heading(format!("Installing {name}").into());
        self.window.set_body(texts::WINDOWS_INSTALL_GOES_ON.into());
        self.window.set_indeterminate(true);
        self.window.set_secondary_text("Cancel".into());
        self.set_note(texts::WINDOWS_INSTALLING_NOTE, false);
        self.window.invoke_grab_focus();
    }

    pub(crate) fn show_progress(&self, received: u64, total: u64) {
        let part = received as f64 / total.max(1) as f64;
        self.window.set_progress(part.min(1.0) as f32);
        self.set_note(&texts::progress(received, total), false);
    }

    pub(crate) fn show_download_failed(
        &mut self,
        message: &str,
        english: bool,
        suggest_settings: bool,
    ) {
        self.show_message(message, true);
        if suggest_settings {
            self.window.set_primary_text("Open Windows Settings".into());
            let other = if english { "Use English" } else { "Close" };
            self.window.set_secondary_text(other.into());
        } else {
            self.window.set_primary_text("Try again".into());
            let other = if english { "Use English" } else { "Close" };
            self.window.set_secondary_text(other.into());
        }
    }

    pub(crate) fn downloading(&self) -> bool {
        self.window.get_view() == ReadView::Downloading
    }

    pub(crate) fn primary_is_retry(&self) -> bool {
        self.window.get_primary_text() == "Try again"
    }

    pub(crate) fn primary_is_settings(&self) -> bool {
        self.window.get_primary_text() == "Open Windows Settings"
    }

    /// What a reading found.
    pub(crate) fn show(&mut self, answer: Answer) {
        if answer.flat.is_some() {
            self.flat = answer.flat;
        }
        self.listing = answer.listing;
        self.offer = None;
        self.window.set_search_query("".into());
        self.window.set_picker_open(false);
        self.show_choices("");
        match answer.outcome {
            Outcome::Text(text) if text.trim().is_empty() => {
                self.show_message(texts::NO_TEXT, false);
            }
            Outcome::Text(text) => {
                let tag = self.active_script_tag();
                self.window.set_text_font(text_font_for(tag, &text).into());
                self.window.set_text(text.into());
                self.clear(ReadView::Text);
                self.set_note(texts::HINT, false);
                self.window.invoke_grab_focus();
            }
            Outcome::Codes(codes) => {
                let codes: Vec<ReadCode> = codes
                    .iter()
                    .map(|code| ReadCode {
                        text: code.text().into(),
                        shown: tt_core::capture::qr::visible(code.text()).into(),
                        link: code.link().is_some(),
                    })
                    .collect();
                self.clear(ReadView::Codes);
                self.window.set_codes(ModelRc::new(VecModel::from(codes)));
                // an area with a code and text is not a dead end
                self.window.set_secondary_text("Read text instead".into());
                self.keep_inside();
                self.window.invoke_grab_focus();
            }
            Outcome::Offer(kind) => self.show_offer(kind),
            Outcome::Failed(message) => self.show_message(message, true),
            Outcome::Cancelled => self.show_message("", false),
        }
    }

    pub(crate) fn filter_languages(&self, query: &str) {
        self.show_choices(query);
    }

    /// Tag whose script governs the active language label and recognised text box.
    fn active_script_tag(&self) -> &str {
        let Some(active) = self.listing.active() else {
            return "";
        };
        if !active.tag.is_empty() {
            return &active.tag;
        }
        // `Automatic` displays the resolved language's native name in `detail`.
        self.listing
            .languages
            .iter()
            .skip(1)
            .find(|c| c.name == active.detail)
            .map_or("", |c| c.tag.as_str())
    }

    fn show_choices(&self, query: &str) {
        let window = &*self.window;
        window.set_has_languages(!self.listing.languages.is_empty());
        let active_label = self
            .listing
            .active()
            .map(|c| {
                if c.tag.is_empty() && !c.detail.is_empty() {
                    format!("Automatic ({})", c.detail)
                } else {
                    c.name.clone()
                }
            })
            .unwrap_or_default();
        let active_tag = self.active_script_tag();
        window.set_language_label(active_label.into());
        window.set_language_font(script_font(active_tag).into());
        window.set_engine_tip(self.listing.engine_tip().into());

        let mut items = Vec::new();
        let mut seen_installed = false;
        let mut seen_downloadable = false;
        for (index, choice) in self.listing.languages.iter().enumerate() {
            if !matches_query(choice, query) {
                continue;
            }
            let section = if choice.installed && !seen_installed {
                seen_installed = true;
                "Installed"
            } else if !choice.installed && !seen_downloadable {
                seen_downloadable = true;
                "Available to download"
            } else {
                ""
            };
            let font = if choice.tag.is_empty() {
                script_font(active_tag)
            } else {
                script_font(&choice.tag)
            };
            items.push(LanguageItem {
                index: i32::try_from(index).unwrap_or(0),
                name: choice.name.as_str().into(),
                detail: choice.detail.as_str().into(),
                font: font.into(),
                installed: choice.installed,
                selected: index == self.listing.language,
                section: section.into(),
            });
        }
        window.set_language_items(ModelRc::new(VecModel::from(items)));
    }

    /// Fits the picker/text height and keeps all four sides inside the work area.
    fn keep_inside(&self) {
        fit_and_place(&self.window, self.screen.get(), self.moved.get());
        let weak = self.window.as_weak();
        let screen = Rc::clone(&self.screen);
        let moved = Rc::clone(&self.moved);
        Timer::single_shot(Duration::ZERO, move || {
            if let Some(window) = weak.upgrade() {
                fit_and_place(&window, screen.get(), moved.get());
            }
        });
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        let had_keyboard = crate::native::handle(self.window.window())
            .and_then(Target::from_window)
            .is_some_and(|window| window.is_foreground());
        release_modifiers(self.window.window());
        if had_keyboard && let Some(previous) = &self.previous {
            previous.activate();
        }
    }
}

fn wire(
    window: &ReadWindow,
    events: Rc<dyn Fn(Event)>,
    screen: Rc<Cell<Screen>>,
    moved: Rc<Cell<bool>>,
) {
    // not from inside a callback: the panel may go
    let send = move |event: Event| {
        let events = Rc::clone(&events);
        Timer::single_shot(Duration::ZERO, move || events(event));
    };
    let s = send.clone();
    window.on_dismiss(move || s(Event::Close));
    let s = send.clone();
    window.window().on_close_requested(move || {
        s(Event::Close);
        CloseRequestResponse::KeepWindowShown
    });
    let s = send.clone();
    window.on_pick_language(move |at| {
        if let Ok(at) = usize::try_from(at) {
            s(Event::Language(at));
        }
    });
    let s = send.clone();
    window.on_search_changed(move |query| {
        s(Event::Search(query.into()));
    });
    let weak = window.as_weak();
    let sc = Rc::clone(&screen);
    let mv = Rc::clone(&moved);
    window.on_picker_toggled(move || {
        if let Some(window) = weak.upgrade() {
            fit_and_place(&window, sc.get(), mv.get());
            let weak = window.as_weak();
            let sc = Rc::clone(&sc);
            let mv = Rc::clone(&mv);
            Timer::single_shot(Duration::ZERO, move || {
                if let Some(window) = weak.upgrade() {
                    fit_and_place(&window, sc.get(), mv.get());
                }
            });
        }
    });
    let weak = window.as_weak();
    let s = send.clone();
    window.on_copy(move || {
        if let Some(window) = weak.upgrade() {
            s(Event::Copy(window.get_text().into()));
        }
    });
    let weak = window.as_weak();
    let s = send.clone();
    window.on_copy_code(move |at| {
        if let Some(code) = code(&weak, at) {
            s(Event::Copy(code.text.into()));
        }
    });
    let weak = window.as_weak();
    let s = send.clone();
    window.on_open_code(move |at| {
        // checked again: only a plain web address is ever opened
        if let Some(code) = code(&weak, at)
            && let Some(url) = tt_core::capture::qr::safe_link(&code.text)
        {
            s(Event::Open(url.to_owned()));
        }
    });
    let weak = window.as_weak();
    let s = send.clone();
    window.on_primary(move || {
        if weak.upgrade().is_some() {
            s(Event::Primary);
        }
    });
    let weak = window.as_weak();
    let s = send.clone();
    window.on_secondary(move || {
        let Some(window) = weak.upgrade() else {
            return;
        };
        match window.get_secondary_text().as_str() {
            "Cancel" => s(Event::CancelDownload),
            "Use English" => s(Event::UseEnglish),
            "Not now" => s(Event::NotNow),
            "Open Windows Settings" => s(Event::OpenSettings),
            "Read text instead" => s(Event::ReadText),
            _ => s(Event::Close),
        }
    });
    let weak = window.as_weak();
    let mv = Rc::clone(&moved);
    window.on_drag(move |dx, dy| {
        if let Some(window) = weak.upgrade() {
            mv.set(true);
            let win = window.window();
            let (at, scale) = (win.position(), win.scale_factor());
            win.set_position(PhysicalPosition::new(
                at.x + (dx * scale).round() as i32,
                at.y + (dy * scale).round() as i32,
            ));
        }
    });
    let weak = window.as_weak();
    let sc = Rc::clone(&screen);
    let mv = Rc::clone(&moved);
    window.on_drag_ended(move || {
        if let Some(window) = weak.upgrade() {
            if mv.get() {
                refresh_screen(&window, &sc);
            }
            fit_and_place(&window, sc.get(), mv.get());
        }
    });
    // Event-driven re-placement when DPI changes (moved to a scaled monitor) or layout resizes.
    let weak = window.as_weak();
    window.window().on_winit_window_event(move |_, event| {
        match event {
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                let mut current = screen.get();
                current.dpi = (*scale_factor * 96.0).round().max(96.0) as u32;
                screen.set(current);
                let weak = weak.clone();
                let screen = Rc::clone(&screen);
                let moved = Rc::clone(&moved);
                Timer::single_shot(Duration::ZERO, move || {
                    if let Some(window) = weak.upgrade() {
                        if moved.get() {
                            refresh_screen(&window, &screen);
                        }
                        fit_and_place(&window, screen.get(), moved.get());
                    }
                });
            }
            WindowEvent::Resized(_) => {
                let weak = weak.clone();
                let screen = Rc::clone(&screen);
                let moved = Rc::clone(&moved);
                Timer::single_shot(Duration::ZERO, move || {
                    if let Some(window) = weak.upgrade() {
                        fit_and_place(&window, screen.get(), moved.get());
                    }
                });
            }
            _ => {}
        }
        EventResult::Propagate
    });
}

/// Adopts the work area and DPI of the monitor now holding the dragged panel's centre.
fn refresh_screen(window: &ReadWindow, screen: &Cell<Screen>) {
    if cfg!(test) {
        return;
    }
    let win = window.window();
    let (pos, size) = (win.position(), win.size());
    let center = WinPoint {
        x: pos.x.saturating_add((size.width / 2) as i32),
        y: pos.y.saturating_add((size.height / 2) as i32),
    };
    if let Ok(monitor) = monitor_at(center) {
        let work = Rect::from_edges(
            i64::from(monitor.work.x),
            i64::from(monitor.work.y),
            i64::from(monitor.work.x) + i64::from(monitor.work.width),
            i64::from(monitor.work.y) + i64::from(monitor.work.height),
        );
        if !work.is_empty() {
            let mut current = screen.get();
            current.work = work;
            current.dpi = monitor.dpi;
            screen.set(current);
        }
    }
}

/// The code at `at`; -1 is the first web address.
fn code(window: &slint::Weak<ReadWindow>, at: i32) -> Option<ReadCode> {
    use slint::Model;
    let codes = window.upgrade()?.get_codes();
    match usize::try_from(at) {
        Ok(at) => codes.row_data(at),
        Err(_) => codes.iter().find(|code| code.link),
    }
}

/// Computes `(picker_max_height, text_height)` so the panel fits inside `work` with `GAP`
/// margin on both vertical edges. The language list shrinks and scrolls first; only on very
/// short screens does the text box also shrink so the search field, Copy and Close stay visible.
pub(crate) fn fit_heights(
    work: Rect,
    dpi: u32,
    wanted_height: f32,
    picker_list_height: f32,
    picker_open: bool,
    text_shown: bool,
    current_text_height: f32,
) -> (f32, f32) {
    if work.is_empty() {
        return (DEFAULT_PICKER_MAX, DEFAULT_TEXT_HEIGHT);
    }
    let scale = dpi.max(96) as f32 / 96.0;
    let available = (work.height as f32 / scale - 2.0 * GAP).max(0.0);
    let text_part = if text_shown { current_text_height } else { 0.0 };
    let fixed = (wanted_height - picker_list_height - text_part).max(0.0);

    if picker_open {
        if text_shown {
            let room_for_picker = (available - fixed - DEFAULT_TEXT_HEIGHT).floor();
            if room_for_picker >= MIN_PICKER_MAX {
                (room_for_picker.min(DEFAULT_PICKER_MAX), DEFAULT_TEXT_HEIGHT)
            } else {
                let text_h = (available - fixed - MIN_PICKER_MAX)
                    .floor()
                    .clamp(MIN_TEXT_HEIGHT, DEFAULT_TEXT_HEIGHT);
                (MIN_PICKER_MAX, text_h)
            }
        } else {
            let picker_max = (available - fixed)
                .floor()
                .clamp(MIN_PICKER_MAX, DEFAULT_PICKER_MAX);
            (picker_max, DEFAULT_TEXT_HEIGHT)
        }
    } else {
        let text_h = if text_shown {
            (available - fixed)
                .floor()
                .clamp(MIN_TEXT_HEIGHT, DEFAULT_TEXT_HEIGHT)
        } else {
            DEFAULT_TEXT_HEIGHT
        };
        (DEFAULT_PICKER_MAX, text_h)
    }
}

/// Clamps `pos` so all four sides of a `size` window stay inside `work` with a `GAP` margin.
pub(crate) fn clamp_place(
    work: Rect,
    dpi: u32,
    pos: (i32, i32),
    size: (u32, u32),
) -> PhysicalPosition {
    let scale = dpi.max(96) as f32 / 96.0;
    let margin = (GAP * scale).round() as i64;
    let clamp_axis = |value: i64, start: i64, end: i64, len: u32| -> i32 {
        let len = i64::from(len);
        let low = start + margin;
        let high = end - margin - len;
        if high >= low {
            value.clamp(low, high) as i32
        } else {
            value.clamp(start, (end - len).max(start)) as i32
        }
    };
    PhysicalPosition::new(
        clamp_axis(i64::from(pos.0), work.left(), work.right(), size.0),
        clamp_axis(i64::from(pos.1), work.top(), work.bottom(), size.1),
    )
}

/// Right of the picture, else left of it, else inside its right edge; in the middle without one.
/// All four sides stay inside `screen.work` with `GAP` margin.
pub(crate) fn initial_place(screen: Screen, size: (u32, u32)) -> PhysicalPosition {
    let work = screen.work;
    let scale = screen.dpi.max(96) as f32 / 96.0;
    let margin = (GAP * scale).round() as i64;
    let (width, height) = (i64::from(size.0), i64::from(size.1));
    let (x, y) = match screen.at {
        Some(at) => {
            let right = at.right() + margin;
            let left = at.left() - margin - width;
            let x = if right + width <= work.right() - margin {
                right
            } else if left >= work.left() + margin {
                left
            } else {
                work.right() - margin - width
            };
            (x, at.top())
        }
        None => (
            work.left() + (i64::from(work.width) - width) / 2,
            work.top() + (i64::from(work.height) - height) / 2,
        ),
    };
    clamp_place(work, screen.dpi, (x as i32, y as i32), size)
}

/// Places the panel: before the user moves it, picks its initial spot beside `screen.at`;
/// after the user moves it, only clamps `current` inside all four sides of `screen.work`.
pub(crate) fn panel_place(
    screen: Screen,
    size: (u32, u32),
    moved: bool,
    current: (i32, i32),
) -> PhysicalPosition {
    if moved {
        clamp_place(screen.work, screen.dpi, current, size)
    } else {
        initial_place(screen, size)
    }
}

/// Shrinks the language list (and text box on tiny screens) so the window fits inside `screen.work`,
/// then places or clamps it using the target monitor's DPI.
fn fit_and_place(window: &ReadWindow, screen: Screen, moved: bool) {
    if screen.work.is_empty() {
        return;
    }
    let picker_open = window.get_picker_open();
    let text_shown = window.get_view() == ReadView::Text;
    let (picker_max, text_h) = fit_heights(
        screen.work,
        screen.dpi,
        window.get_wanted_height(),
        window.get_picker_list_height(),
        picker_open,
        text_shown,
        window.get_text_height(),
    );
    if (picker_max - window.get_picker_max_height()).abs() >= 1.0 {
        window.set_picker_max_height(picker_max);
    }
    if (text_h - window.get_text_height()).abs() >= 1.0 {
        window.set_text_height(text_h);
    }
    let wanted_h = window.get_wanted_height().max(1.0);
    let target = crate::card::physical_size((WIDTH, wanted_h), screen.dpi);
    let actual = window.window().size();
    let size = (target.0.max(actual.width), target.1.max(actual.height));
    let current = window.window().position();
    let at = panel_place(screen, size, moved, (current.x, current.y));
    window.window().set_position(at);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::physical_size;

    fn assert_inside_with_margin(work: Rect, dpi: u32, pos: PhysicalPosition, size: (u32, u32)) {
        let scale = dpi.max(96) as f32 / 96.0;
        let margin = (GAP * scale).round() as i64;
        let left = i64::from(pos.x);
        let top = i64::from(pos.y);
        let right = left + i64::from(size.0);
        let bottom = top + i64::from(size.1);
        assert!(
            left >= work.left() + margin,
            "left {left} < work.left()+margin {} (dpi {dpi}, work {work:?})",
            work.left() + margin
        );
        assert!(
            top >= work.top() + margin,
            "top {top} < work.top()+margin {} (dpi {dpi}, work {work:?})",
            work.top() + margin
        );
        assert!(
            right <= work.right() - margin,
            "right {right} > work.right()-margin {} (dpi {dpi}, work {work:?})",
            work.right() - margin
        );
        assert!(
            bottom <= work.bottom() - margin,
            "bottom {bottom} > work.bottom()-margin {} (dpi {dpi}, work {work:?})",
            work.bottom() - margin
        );
    }

    #[test]
    fn initial_placement_stays_inside_work_area_across_scales_100_to_200() {
        for dpi in [96, 120, 144, 168, 192] {
            let work = Rect::from_edges(0, 0, 1920, 1000);
            let size = physical_size((WIDTH, 340.0), dpi);
            // Picture near left edge -> panel goes right.
            let at_left = Rect::from_edges(40, 100, 340, 300);
            let pos = initial_place(
                Screen {
                    work,
                    dpi,
                    at: Some(at_left),
                },
                size,
            );
            assert_inside_with_margin(work, dpi, pos, size);
            assert!(i64::from(pos.x) > at_left.right());

            // Picture near right edge -> panel flips left.
            let at_right = Rect::from_edges(1500, 800, 1900, 980);
            let pos = initial_place(
                Screen {
                    work,
                    dpi,
                    at: Some(at_right),
                },
                size,
            );
            assert_inside_with_margin(work, dpi, pos, size);
            assert!(i64::from(pos.x) + i64::from(size.0) < at_right.left());

            // Picture fills screen -> panel stays inside right edge.
            let pos = initial_place(
                Screen {
                    work,
                    dpi,
                    at: Some(work),
                },
                size,
            );
            assert_inside_with_margin(work, dpi, pos, size);

            // Centered without a picture.
            let pos = initial_place(
                Screen {
                    work,
                    dpi,
                    at: None,
                },
                size,
            );
            assert_inside_with_margin(work, dpi, pos, size);
        }
    }

    #[test]
    fn second_monitor_with_negative_coords_and_both_scale_directions_stays_inside() {
        // Secondary monitor left of primary at 150 %, picture near right seam -> must stay on left monitor.
        let left_150 = Rect::from_edges(-1920, -200, 0, 840);
        let size_150 = physical_size((WIDTH, 360.0), 144);
        let pos = initial_place(
            Screen {
                work: left_150,
                dpi: 144,
                at: Some(Rect::from_edges(-300, 600, -10, 820)),
            },
            size_150,
        );
        assert_inside_with_margin(left_150, 144, pos, size_150);

        // Secondary monitor right of primary at 100 % (downscale from 175 % creation monitor).
        let right_100 = Rect::from_edges(1920, 0, 3840, 1040);
        let size_100 = physical_size((WIDTH, 360.0), 96);
        let pos = initial_place(
            Screen {
                work: right_100,
                dpi: 96,
                at: Some(Rect::from_edges(3500, 800, 3830, 1020)),
            },
            size_100,
        );
        assert_inside_with_margin(right_100, 96, pos, size_100);
    }

    #[test]
    fn taskbar_on_each_side_is_respected() {
        let cases = [
            Rect::from_edges(0, 0, 1920, 996),   // bottom taskbar
            Rect::from_edges(0, 84, 1920, 1080), // top taskbar
            Rect::from_edges(96, 0, 1920, 1080), // left taskbar
            Rect::from_edges(0, 0, 1824, 1080),  // right taskbar
        ];
        let dpi = 168;
        let size = physical_size((WIDTH, 360.0), dpi);
        for work in cases {
            for at in [
                Some(Rect::from_edges(
                    work.left(),
                    work.top(),
                    work.left() + 200,
                    work.top() + 150,
                )),
                Some(Rect::from_edges(
                    work.right() - 200,
                    work.bottom() - 150,
                    work.right(),
                    work.bottom(),
                )),
                None,
            ] {
                let pos = initial_place(Screen { work, dpi, at }, size);
                assert_inside_with_margin(work, dpi, pos, size);
            }
        }
    }

    #[test]
    fn after_user_moves_panel_it_only_clamps_and_never_resets() {
        let work = Rect::from_edges(0, 0, 1920, 1000);
        let screen = Screen {
            work,
            dpi: 144,
            at: Some(Rect::from_edges(100, 100, 400, 300)),
        };
        let compact = physical_size((WIDTH, 320.0), screen.dpi);
        let initial = panel_place(screen, compact, false, (0, 0));

        // User drags panel to (900, 200): fits inside work, so stays at exact user position.
        let user_pos = (900, 200);
        assert_ne!(PhysicalPosition::new(user_pos.0, user_pos.1), initial);
        let kept = panel_place(screen, compact, true, user_pos);
        assert_eq!(kept, PhysicalPosition::new(900, 200));

        // Language picker opens near the bottom -> panel grows taller: x stays at 900, only y clamps up.
        let expanded = physical_size((WIDTH, 560.0), screen.dpi);
        let near_bottom = (900, 620);
        let clamped = panel_place(screen, expanded, true, near_bottom);
        assert_eq!(clamped.x, 900, "x stays where the user put it");
        assert!(clamped.y < near_bottom.1, "y moved up so bottom fits");
        assert_inside_with_margin(work, screen.dpi, clamped, expanded);

        // User drags past left/top/right/bottom -> all four sides clamp back inside work with margin.
        for outside in [(-500, -300), (2500, 1500), (-50, 400), (1700, -40)] {
            let clamped = panel_place(screen, expanded, true, outside);
            assert_inside_with_margin(work, screen.dpi, clamped, expanded);
        }
    }

    #[test]
    fn short_scaled_work_areas_shrink_picker_list_and_keep_controls_visible() {
        // Fixed chrome (header, language row, picker search/padding, note, Copy/Close) ~ 218 logical px.
        let fixed = 218.0;
        let full_wanted = fixed + DEFAULT_PICKER_MAX + DEFAULT_TEXT_HEIGHT;

        // 1366x768 at 125 % (48 logical px taskbar -> 708 px work height -> 566.4 logical px).
        let work_1366 = Rect::from_edges(0, 0, 1366, 708);
        let (picker_125, text_125) = fit_heights(
            work_1366,
            120,
            full_wanted,
            DEFAULT_PICKER_MAX,
            true,
            true,
            DEFAULT_TEXT_HEIGHT,
        );
        assert!(
            (MIN_PICKER_MAX..DEFAULT_PICKER_MAX).contains(&picker_125),
            "picker shrunk for 1366x768@125%: got {picker_125}"
        );
        assert_eq!(text_125, DEFAULT_TEXT_HEIGHT);
        let new_h = fixed + picker_125 + text_125;
        let phys = physical_size((WIDTH, new_h), 120);
        let margin = (GAP * 1.25).round() as u32;
        assert!(phys.1 + 2 * margin <= work_1366.height);

        // Idempotent when called again with the shrunk height.
        let (picker_again, text_again) =
            fit_heights(work_1366, 120, new_h, picker_125, true, true, text_125);
        assert_eq!((picker_again, text_again), (picker_125, text_125));

        // 1920x1080 at 175 % (48 logical px taskbar -> 996 px work height -> 569.1 logical px).
        let work_1080 = Rect::from_edges(0, 0, 1920, 996);
        let (picker_175, text_175) = fit_heights(
            work_1080,
            168,
            full_wanted,
            DEFAULT_PICKER_MAX,
            true,
            true,
            DEFAULT_TEXT_HEIGHT,
        );
        assert!(
            (MIN_PICKER_MAX..DEFAULT_PICKER_MAX).contains(&picker_175),
            "picker shrunk for 1920x1080@175%: got {picker_175}"
        );
        assert_eq!(text_175, DEFAULT_TEXT_HEIGHT);
        let phys_175 = physical_size((WIDTH, fixed + picker_175 + text_175), 168);
        let margin_175 = (GAP * 1.75).round() as u32;
        assert!(phys_175.1 + 2 * margin_175 <= work_1080.height);

        // Very short screen (1280x720 at 150 %, work height 648 -> 432 logical px):
        // picker reaches MIN_PICKER_MAX and text box shrinks so Copy/Close/Search stay visible.
        let work_tiny = Rect::from_edges(0, 0, 1280, 648);
        let (picker_tiny, text_tiny) = fit_heights(
            work_tiny,
            144,
            full_wanted,
            DEFAULT_PICKER_MAX,
            true,
            true,
            DEFAULT_TEXT_HEIGHT,
        );
        assert_eq!(picker_tiny, MIN_PICKER_MAX);
        assert!((MIN_TEXT_HEIGHT..DEFAULT_TEXT_HEIGHT).contains(&text_tiny));
        let phys_tiny = physical_size((WIDTH, fixed + picker_tiny + text_tiny), 144);
        let margin_tiny = (GAP * 1.5).round() as u32;
        assert!(phys_tiny.1 + 2 * margin_tiny <= work_tiny.height);
    }
}
