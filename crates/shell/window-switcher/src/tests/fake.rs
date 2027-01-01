//! A desktop with invented windows. Every call that would touch the real one is noted.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use i_slint_backend_testing::mock_elapsed_time;
use slint::ComponentHandle;
use slint::winit_030::winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey, SmolStr};
use tt_core::switcher::{Open, RawWindow, RectF, Snapshot};
use tt_core::{Appearance, HighContrast, Hotkey, Modifiers, Rgb};
use tt_win::app_tabs::{self, CancelToken, StartRead};
use tt_win::window_style::Rect;
use tt_win::windows_list::WindowState;

use crate::keys::Stroke;
use crate::switcher::Opening;
use crate::system::{
    Deliver, IconJob, IconSizes, PreviewHandle, ReadTab, ReadTabs, Ready, Screen, System, TabToken,
};
use crate::ui::{SwitcherData, SwitcherWindow};
use crate::{Host, Switcher};

/// The handle of the switcher's own window.
pub(super) const OURS: isize = 999;

pub(super) type Log = Rc<RefCell<Vec<String>>>;

pub(super) struct PendingTabRead {
    pub(super) window: isize,
    pub(super) token: CancelToken,
    pub(super) on_done: Box<dyn FnOnce(ReadTabs) + Send>,
}

pub(super) fn fake_tabs(titles: &[(&str, bool)], truncated: bool) -> ReadTabs {
    ReadTabs {
        items: titles
            .iter()
            .enumerate()
            .map(|(idx, &(title, active))| ReadTab {
                title: title.to_owned(),
                active,
                token: TabToken::Fake(idx),
            })
            .collect(),
        truncated,
    }
}

pub(super) struct Fake {
    pub(super) windows: RefCell<Option<Snapshot>>,
    pub(super) log: Log,
    pub(super) held: Cell<Modifiers>,
    pub(super) right_alt: Cell<bool>,
    pub(super) now: Cell<Instant>,
    pub(super) motion: Cell<bool>,
    pub(super) front: Cell<isize>,
    /// Activating one of these does not bring it to the front.
    pub(super) refusing: RefCell<HashSet<isize>>,
    pub(super) states: RefCell<HashMap<isize, WindowState>>,
    pub(super) elevated: RefCell<HashSet<isize>>,
    /// Activating this window panics.
    pub(super) explosive: Cell<isize>,
    pub(super) no_preview: Cell<bool>,
    /// Number of currently registered live fake thumbnails and peak simultaneous count.
    pub(super) live_thumbs: Rc<Cell<usize>>,
    pub(super) peak_thumbs: Rc<Cell<usize>>,
    pub(super) screen: Cell<Screen>,
    ready: RefCell<Option<Ready>>,
    pub(super) deliver: RefCell<Option<Deliver>>,
    pub(super) icon_sizes: Cell<Option<IconSizes>>,
    /// Pending async tab reads queued by `System::read_tabs`.
    pub(super) tab_reads: RefCell<Vec<PendingTabRead>>,
    /// Windows whose `read_tabs` call returns `StartRead::Busy` (same process still busy).
    pub(super) tab_read_busy: RefCell<HashSet<isize>>,
    /// Windows whose `read_tabs` call returns `StartRead::NotPossible` (gone / no access).
    pub(super) tab_read_not_possible: RefCell<HashSet<isize>>,
    /// Windows whose `select_tab` silently finds the tab vanished.
    pub(super) tab_select_vanished: RefCell<HashSet<isize>>,
}

impl Fake {
    fn new(windows: Snapshot) -> Self {
        Self {
            front: Cell::new(windows.foreground),
            windows: RefCell::new(Some(windows)),
            log: Log::default(),
            held: Cell::new(Modifiers::ALT),
            right_alt: Cell::new(false),
            now: Cell::new(Instant::now()),
            motion: Cell::new(true),
            refusing: RefCell::default(),
            states: RefCell::default(),
            elevated: RefCell::default(),
            explosive: Cell::new(0),
            no_preview: Cell::new(false),
            live_thumbs: Rc::new(Cell::new(0)),
            peak_thumbs: Rc::new(Cell::new(0)),
            screen: Cell::new(Screen {
                work: Rect {
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1040,
                },
                scale: 1.0,
            }),
            ready: RefCell::new(None),
            deliver: RefCell::new(None),
            icon_sizes: Cell::new(None),
            tab_reads: RefCell::default(),
            tab_read_busy: RefCell::default(),
            tab_read_not_possible: RefCell::default(),
            tab_select_vanished: RefCell::default(),
        }
    }

    fn note(&self, line: String) {
        self.log.borrow_mut().push(line);
    }
}

struct Thumbnail {
    source: isize,
    log: Log,
    live_thumbs: Rc<Cell<usize>>,
}

impl PreviewHandle for Thumbnail {
    fn update(&self, _area: RectF, _scale: f32, opacity: u8) {
        self.log
            .borrow_mut()
            .push(format!("update {} {opacity}", self.source));
    }

    fn set_opacity(&self, opacity: u8) {
        self.log
            .borrow_mut()
            .push(format!("opacity {} {opacity}", self.source));
    }

    fn hide(&self) {
        self.log.borrow_mut().push(format!("hide {}", self.source));
    }
}

impl Drop for Thumbnail {
    fn drop(&mut self) {
        self.live_thumbs
            .set(self.live_thumbs.get().saturating_sub(1));
        self.log
            .borrow_mut()
            .push(format!("unpreview {}", self.source));
    }
}

impl System for Fake {
    fn read(&self) -> Option<Snapshot> {
        self.windows.borrow().clone()
    }

    fn load(&self, _icons: Vec<IconJob>, sizes: IconSizes, deliver: Deliver) {
        self.icon_sizes.set(Some(sizes));
        *self.deliver.borrow_mut() = Some(deliver);
    }

    fn screen(&self) -> Option<Screen> {
        Some(self.screen.get())
    }

    fn show(
        &self,
        ui: &SwitcherWindow,
        _at: Rect,
        ready: Ready,
    ) -> Result<(), slint::PlatformError> {
        slint::ComponentHandle::show(ui)?;
        *self.ready.borrow_mut() = Some(ready);
        Ok(())
    }

    fn reveal(&self, _window: isize, _at: Rect) {
        self.note("reveal".into());
    }

    fn set_alpha(&self, _window: isize, alpha: u8) {
        self.note(format!("alpha {alpha}"));
    }

    fn activate(&self, window: isize) -> bool {
        assert!(window != self.explosive.get(), "made to fail");
        self.note(format!("activate {window}"));
        let works = !self.refusing.borrow().contains(&window);
        if works {
            self.front.set(window);
        }
        works
    }

    fn state(&self, window: isize, _pid: u32) -> WindowState {
        self.states
            .borrow()
            .get(&window)
            .copied()
            .unwrap_or(WindowState::Ready)
    }

    fn is_elevated(&self, window: isize) -> bool {
        self.elevated.borrow().contains(&window)
    }

    fn is_foreground(&self, window: isize) -> bool {
        self.front.get() == window
    }

    fn held(&self) -> Modifiers {
        self.held.get()
    }

    fn right_alt_down(&self) -> bool {
        self.right_alt.get()
    }

    fn now(&self) -> Instant {
        self.now.get()
    }

    fn animations(&self) -> bool {
        self.motion.get()
    }

    fn preview(
        &self,
        _on: isize,
        source: isize,
        area: RectF,
        _scale: f32,
        opacity: u8,
    ) -> Option<Box<dyn PreviewHandle>> {
        assert!(area.width > 0.0 && area.height > 0.0);
        if self.no_preview.get() {
            return None;
        }
        self.note(format!("preview {source}"));
        if opacity < u8::MAX {
            self.note(format!("opacity {source} {opacity}"));
        }
        let now_live = self.live_thumbs.get() + 1;
        self.live_thumbs.set(now_live);
        if now_live > self.peak_thumbs.get() {
            self.peak_thumbs.set(now_live);
        }
        Some(Box::new(Thumbnail {
            source,
            log: self.log.clone(),
            live_thumbs: Rc::clone(&self.live_thumbs),
        }))
    }

    fn supports_tabs(&self, process: &str, class: &str) -> bool {
        if class.is_empty() {
            app_tabs::supports(process)
        } else {
            app_tabs::supports_window(process, class)
        }
    }

    fn read_tabs(
        &self,
        window: isize,
        token: CancelToken,
        on_done: Box<dyn FnOnce(ReadTabs) + Send>,
    ) -> StartRead {
        if token.is_cancelled() || self.tab_read_not_possible.borrow().contains(&window) {
            self.note(format!("read_tabs_not_possible {window}"));
            return StartRead::NotPossible;
        }
        if self.tab_read_busy.borrow().contains(&window) {
            self.note(format!("read_tabs_busy {window}"));
            return StartRead::Busy;
        }
        self.note(format!("read_tabs {window}"));
        self.tab_reads.borrow_mut().push(PendingTabRead {
            window,
            token,
            on_done,
        });
        StartRead::Started
    }

    fn select_tab(&self, window: isize, token: TabToken) {
        let idx = match token {
            TabToken::Fake(i) => i,
            TabToken::Live(_) => usize::MAX,
        };
        if self.tab_select_vanished.borrow().contains(&window) {
            self.note(format!("select_tab_vanished {window} {idx}"));
        } else {
            self.note(format!("select_tab {window} {idx}"));
        }
    }
}

pub(super) struct FakeHost {
    pub(super) notices: RefCell<Vec<String>>,
    pub(super) excluded: RefCell<Vec<isize>>,
    /// The window the popup would return to, while it is open.
    pub(super) popup_origin: Cell<Option<isize>>,
    pub(super) layout: Cell<crate::SwitcherLayout>,
    pub(super) show_tabs: Cell<bool>,
    pub(super) dark: Cell<bool>,
    pub(super) contrast: Cell<bool>,
    /// The contrast theme on white instead of black.
    pub(super) light_contrast: Cell<bool>,
    pub(super) settings_opened: Cell<usize>,
    pub(super) on_open_settings: RefCell<Option<Box<dyn Fn()>>>,
}

impl Default for FakeHost {
    fn default() -> Self {
        Self {
            notices: RefCell::default(),
            excluded: RefCell::default(),
            popup_origin: Cell::new(None),
            layout: Cell::new(crate::SwitcherLayout::List),
            show_tabs: Cell::new(true),
            dark: Cell::new(false),
            contrast: Cell::new(false),
            light_contrast: Cell::new(false),
            settings_opened: Cell::new(0),
            on_open_settings: RefCell::new(None),
        }
    }
}

/// A dark contrast theme, or a light one.
fn contrast(light: bool) -> HighContrast {
    let (background, text) = (Rgb(0, 0, 0), Rgb(255, 255, 255));
    let mut theme = HighContrast {
        background,
        text,
        highlight: Rgb(142, 227, 240),
        highlight_text: Rgb(38, 59, 80),
        disabled: Rgb(166, 166, 166),
    };
    if light {
        theme.background = text;
        theme.text = background;
        theme.highlight = Rgb(0, 120, 215);
        theme.highlight_text = text;
    }
    theme
}

impl Host for FakeHost {
    fn appearance(&self) -> Appearance {
        Appearance {
            dark: self.dark.get(),
            accent: Rgb(0, 95, 184),
            high_contrast: self
                .contrast
                .get()
                .then_some(contrast(self.light_contrast.get())),
        }
    }

    fn layout(&self) -> crate::SwitcherLayout {
        self.layout.get()
    }

    fn show_tabs(&self) -> bool {
        self.show_tabs.get()
    }

    fn notice(&self, text: &str) {
        self.notices.borrow_mut().push(text.into());
    }

    fn excluded_windows(&self) -> Vec<isize> {
        self.excluded.borrow().clone()
    }

    fn close_quick_access(&self) -> Option<isize> {
        self.popup_origin.take()
    }

    fn open_settings(&self) {
        self.settings_opened.set(self.settings_opened.get() + 1);
        if let Some(callback) = self.on_open_settings.borrow().as_ref() {
            callback();
        }
    }
}

/// `(id, app, title)` in stacking order; the first one is in front.
pub(super) fn snapshot(windows: &[(isize, &str, &str)]) -> Snapshot {
    let raw = windows.iter().map(|&(window, app, title)| RawWindow {
        window,
        pid: window as u32,
        title: title.into(),
        visible: true,
        on_screen: true,
        monitor: 1,
        exe: Some(PathBuf::from(format!(r"C:\Fixture\{app}.exe"))),
        description: Some(app.into()),
        ..RawWindow::default()
    });
    Snapshot {
        foreground: windows.first().map_or(0, |w| w.0),
        windows: raw.collect(),
    }
}

/// Flat list 1, 3, 2, 4; the previous window is 2.
pub(super) fn four() -> Snapshot {
    snapshot(&[
        (1, "Editor", "notes.txt"),
        (2, "Browser", "Release plan"),
        (3, "Editor", "Ghi chú"),
        (4, "Mail", "Inbox"),
    ])
}

pub(super) struct Harness {
    pub(super) switcher: Switcher,
    pub(super) fake: Rc<Fake>,
    pub(super) host: Rc<FakeHost>,
}

pub(super) fn chord() -> Hotkey {
    "Alt+`".parse().expect("a hotkey")
}

impl Harness {
    /// Needs a Slint platform on this thread.
    pub(super) fn on_this_platform(windows: Snapshot) -> Self {
        let fake = Rc::new(Fake::new(windows));
        let host = Rc::new(FakeHost::default());
        Self {
            switcher: Switcher::with(host.clone(), fake.clone()),
            fake,
            host,
        }
    }

    pub(super) fn new(windows: Snapshot) -> Self {
        i_slint_backend_testing::init_no_event_loop();
        Self::on_this_platform(windows)
    }

    pub(super) fn press(&self, open: Open) {
        self.switcher.press(open, chord(), self.fake.now.get());
    }

    /// The native window arrives.
    pub(super) fn ready(&self) {
        let ready = self.fake.ready.borrow_mut().take().expect("a window");
        ready(Some(OURS));
    }

    /// Opened and waiting for the modifiers to go up.
    pub(super) fn open(windows: Snapshot) -> Self {
        let harness = Self::new(windows);
        harness.press(Open::Forward);
        harness.ready();
        harness
    }

    pub(super) fn opening(&self) -> Rc<Opening> {
        self.switcher.0.current().expect("open")
    }

    pub(super) fn selected(&self) -> Option<isize> {
        self.opening().session.borrow().selected()
    }

    /// Moves the fake clock and Slint's timers.
    pub(super) fn advance(&self, millis: u64) {
        let by = Duration::from_millis(millis);
        self.fake.now.set(self.fake.now.get() + by);
        mock_elapsed_time(by);
    }

    /// Lets zero timers run.
    pub(super) fn settle(&self) {
        self.advance(1);
    }

    pub(super) fn stroke(&self, stroke: Stroke) -> bool {
        let opening = self.opening();
        // as the window's event handler does it
        let mut consumed = false;
        self.switcher
            .0
            .guard(|inner| consumed = inner.key(&opening, &stroke));
        consumed
    }

    pub(super) fn key(&self, key: NamedKey) -> bool {
        self.stroke(named(key, true))
    }

    /// Simulates a real pointer move in logical client coordinates.
    pub(super) fn pointer_move(&self, x: f32, y: f32) {
        let opening = self.opening();
        self.switcher
            .0
            .guard(|inner| inner.pointer_moved(&opening, x, y));
    }

    pub(super) fn character(&self, text: &str) -> bool {
        self.stroke(press(Key::Character(SmolStr::new(text)), KeyCode::KeyA))
    }

    pub(super) fn digit(&self, code: KeyCode) -> bool {
        self.stroke(press(Key::Character(SmolStr::new("1")), code))
    }

    pub(super) fn left_ctrl(&self) -> bool {
        self.stroke(press(Key::Named(NamedKey::Control), KeyCode::ControlLeft))
    }

    /// Alt goes up, with nothing else held.
    pub(super) fn release_alt(&self) {
        self.fake.held.set(Modifiers::NONE);
        self.stroke(named(NamedKey::Alt, false));
    }

    pub(super) fn log(&self) -> Vec<String> {
        self.fake.log.borrow().clone()
    }

    pub(super) fn logged(&self, start: &str) -> Vec<String> {
        let mut lines = self.log();
        lines.retain(|line| line.starts_with(start));
        lines
    }

    /// Pending window handles awaiting a fake background tab read response.
    pub(super) fn pending_tab_reads(&self) -> Vec<isize> {
        self.fake
            .tab_reads
            .borrow()
            .iter()
            .map(|r| r.window)
            .collect()
    }

    /// Completes the oldest pending tab read for `window` if its token is still active,
    /// returning `true` when the token was not cancelled.
    pub(super) fn deliver_tabs(&self, window: isize, tabs: ReadTabs) -> bool {
        let pos = self
            .fake
            .tab_reads
            .borrow()
            .iter()
            .position(|r| r.window == window);
        let Some(pos) = pos else {
            return false;
        };
        let job = self.fake.tab_reads.borrow_mut().remove(pos);
        if job.token.is_cancelled() {
            return false;
        }
        (job.on_done)(tabs);
        if let Some(opening) = self.switcher.0.current() {
            opening.ui.global::<SwitcherData<'_>>().invoke_loaded();
        }
        true
    }

    /// Delivers a pending tab read even if its token was cancelled (to verify `TabLoader`
    /// drops late/post-close/post-move results if a thread raced past the token check).
    pub(super) fn deliver_tabs_forced(&self, window: isize, tabs: ReadTabs) {
        let pos = self
            .fake
            .tab_reads
            .borrow()
            .iter()
            .position(|r| r.window == window);
        if let Some(pos) = pos {
            let job = self.fake.tab_reads.borrow_mut().remove(pos);
            (job.on_done)(tabs);
            if let Some(opening) = self.switcher.0.current() {
                opening.ui.global::<SwitcherData<'_>>().invoke_loaded();
            }
        }
    }
}

pub(super) fn press(key: Key, code: KeyCode) -> Stroke {
    Stroke {
        pressed: true,
        repeat: false,
        synthetic: false,
        key,
        physical: PhysicalKey::Code(code),
    }
}

pub(super) fn named(key: NamedKey, pressed: bool) -> Stroke {
    Stroke {
        pressed,
        ..press(Key::Named(key), KeyCode::F24)
    }
}
