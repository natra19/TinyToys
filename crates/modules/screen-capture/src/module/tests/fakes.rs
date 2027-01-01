//! The engine's surroundings as plain values: what was shown, started and dropped.

use std::any::Any;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use tt_core::Appearance;
use tt_core::capture::names::Stamp;
use tt_core::capture::{Picture, Point, Rect};
use tt_win::capture_overlay::View;

use super::super::engine::{Env, Output, Windows};
use super::super::*;
use crate::flow::tests::fake::{FakeDesk, at};
use crate::flow::{Desk, Failure, Monitor, WindowInfo};
use crate::overlay::Overlay;
use crate::record::Choices;
use crate::record::card::Clip;
use crate::record::ledger::Ledger;
use crate::record::making::MakingView;
use crate::record::making::tests::{FakeWindow, Seen};
use crate::record::session::tests::fake::{FakeStudio, FakeView, Shared as Deck, folder, inbox};
use crate::record::session::{self, RecordView};
use crate::record::tape::Studio;
use crate::scroll::{Capture, Face, ScrollView, Started};
use crate::toolbar::Chrome;

/// What the fakes saw, in order.
#[derive(Default)]
pub(super) struct Log {
    pub(super) lines: Vec<String>,
    pub(super) overlays: u32,
    pub(super) windows: u32,
    pub(super) captures: Vec<u64>,
    pub(super) later: Vec<(u64, Event)>,
    pub(super) finished: Vec<(u32, u32, Finish)>,
    pub(super) last_shot: Option<Arc<Picture>>,
    pub(super) chrome: Chrome,
    pub(super) view: View,
    pub(super) composing: bool,
    pub(super) countdown: Option<u32>,
    pub(super) starts: Vec<u64>,
    pub(super) scrolls: Vec<Rect>,
    pub(super) scroll_refused: Option<&'static str>,
    pub(super) panels: u32,
    pub(super) face: Option<Face>,
    pub(super) deck: Deck,
    pub(super) inbox: Option<(session::Post, Rc<Receiver<session::Message>>)>,
    pub(super) recorded: Vec<Clip>,
    pub(super) making: Arc<Mutex<Seen>>,
    /// Where recordings go, when a test writes files.
    pub(super) folder: Option<PathBuf>,
    pub(super) remembered: Option<Choices>,
    /// The capture whose countdown watches for a lock.
    pub(super) watching: Option<u64>,
}

pub(super) struct FakeCapture(pub(super) Shared);

impl Capture for FakeCapture {
    fn done(&self) {
        self.0.borrow_mut().lines.push("done".to_owned());
    }
    fn scroll(&self) {
        self.0.borrow_mut().lines.push("scroll".to_owned());
    }
    fn stop_scrolling(&self) {
        self.0.borrow_mut().lines.push("stop".to_owned());
    }
    fn preview(&self, _: u32) {}
}

impl Drop for FakeCapture {
    fn drop(&mut self) {
        self.0.borrow_mut().lines.push("capture gone".to_owned());
    }
}

pub(super) struct FakePanel(pub(super) Shared);

impl ScrollView for FakePanel {
    fn show(&mut self, face: &Face, _: Rect, _: &[Monitor]) {
        self.0.borrow_mut().face = Some(face.clone());
    }
    fn thumbnail(&mut self, _: &Picture) {}
    fn hide(&mut self) {
        self.0.borrow_mut().face = None;
    }
}

impl Drop for FakePanel {
    fn drop(&mut self) {
        let mut log = self.0.borrow_mut();
        log.panels -= 1;
        log.lines.push("panel gone".to_owned());
    }
}

pub(super) type Shared = Rc<RefCell<Log>>;

pub(super) struct FakeOverlay(pub(super) Shared);

impl Overlay for FakeOverlay {
    fn set_view(&self, view: View) {
        self.0.borrow_mut().view = view;
    }
    fn patch(&self, _: Point, _: Picture) {}
    fn set_companions(&self, _: Vec<isize>) {}
}

impl Drop for FakeOverlay {
    fn drop(&mut self) {
        let mut log = self.0.borrow_mut();
        log.overlays -= 1;
        log.lines.push("overlay gone".to_owned());
    }
}

pub(super) struct FakeWindows(pub(super) Shared);

impl Windows for FakeWindows {
    fn show(&mut self, chrome: &Chrome) {
        self.0.borrow_mut().chrome = chrome.clone();
    }
    fn handles(&self) -> Vec<isize> {
        Vec::new()
    }
    fn set_home(&mut self, _: isize) {}
    fn countdown(&mut self, left: Option<(u32, Monitor)>) {
        self.0.borrow_mut().countdown = left.map(|(seconds, _)| seconds);
    }
    fn focus(&mut self) {
        self.0.borrow_mut().lines.push("focus chrome".to_owned());
    }
    fn finish_composition(&mut self) -> bool {
        std::mem::take(&mut self.0.borrow_mut().composing)
    }
}

impl Drop for FakeWindows {
    fn drop(&mut self) {
        let mut log = self.0.borrow_mut();
        log.windows -= 1;
        log.lines.push("windows gone".to_owned());
    }
}

pub(super) struct FakeEnv {
    pub(super) log: Shared,
    pub(super) desk: FakeDesk,
    pub(super) freeze_fails: Option<Failure>,
    /// The window in front, and how it was asked for.
    pub(super) front: Option<WindowInfo>,
    pub(super) asked_from_menu: Option<bool>,
}

impl FakeEnv {
    fn files(&self) -> PathBuf {
        let chosen = self.log.borrow().folder.clone();
        chosen.unwrap_or_else(|| folder().to_path_buf())
    }
}

impl Env for FakeEnv {
    fn freeze(&mut self) -> Result<Box<dyn Desk>, Failure> {
        match self.freeze_fails {
            Some(failure) => Err(failure),
            None => Ok(Box::new(self.desk.clone())),
        }
    }
    fn pointer(&self) -> Point {
        at(50, 50)
    }
    fn front_window(&mut self, menu: bool) -> Option<WindowInfo> {
        self.asked_from_menu = Some(menu);
        self.front.clone()
    }
    fn overlay(&mut self, _: &dyn Desk, capture: u64) -> Result<Box<dyn Overlay>, Failure> {
        let mut log = self.log.borrow_mut();
        log.overlays += 1;
        log.captures.push(capture);
        Ok(Box::new(FakeOverlay(self.log.clone())))
    }
    fn windows(&mut self, capture: u64) -> Box<dyn Windows> {
        let mut log = self.log.borrow_mut();
        log.windows += 1;
        log.captures.push(capture);
        Box::new(FakeWindows(self.log.clone()))
    }
    fn later(&mut self, capture: u64, event: Event) {
        self.log.borrow_mut().later.push((capture, event));
    }
    fn start_later(&mut self, capture: u64) {
        let mut log = self.log.borrow_mut();
        log.lines.push("start later".to_owned());
        log.starts.push(capture);
    }
    fn scroll(&mut self, _: u64, region: Rect) -> Result<Started, &'static str> {
        let mut log = self.log.borrow_mut();
        if let Some(why) = log.scroll_refused {
            return Err(why);
        }
        log.scrolls.push(region);
        log.lines.push("capture".to_owned());
        Ok(Started {
            capture: Box::new(FakeCapture(self.log.clone())),
            elevated: false,
        })
    }
    fn scroll_view(&mut self, _: u64) -> Box<dyn ScrollView> {
        self.log.borrow_mut().panels += 1;
        Box::new(FakePanel(self.log.clone()))
    }
    fn monitors(&mut self) -> Vec<Monitor> {
        self.desk.monitors().to_vec()
    }
    fn now(&self) -> Stamp {
        Stamp {
            year: 2026,
            month: 12,
            day: 29,
            hour: 14,
            minute: 20,
            second: 5,
        }
    }
    fn notice(&mut self, text: &str) {
        self.log.borrow_mut().lines.push(text.to_owned());
    }
    fn watch_delay(&mut self, capture: u64) -> Box<dyn Any> {
        self.log.borrow_mut().watching = Some(capture);
        Box::new(Watch(self.log.clone()))
    }
    fn studio(&mut self) -> Arc<dyn Studio> {
        Arc::new(FakeStudio(self.log.borrow().deck.clone()))
    }
    fn record_post(&mut self, _: u64) -> session::Post {
        let mut log = self.log.borrow_mut();
        let (post, _) = log.inbox.get_or_insert_with(|| {
            let (post, receive) = inbox();
            (post, Rc::new(receive))
        });
        post.clone()
    }
    fn record_view(&mut self, _: u64) -> Box<dyn RecordView> {
        Box::new(FakeView(self.log.borrow().deck.clone()))
    }
    fn making_view(&mut self, _: u64) -> Box<dyn MakingView> {
        Box::new(FakeWindow(self.log.borrow().making.clone()))
    }
    fn capture_temp(&self) -> PathBuf {
        self.files().join("temp")
    }
    fn scraps(&self) -> Ledger {
        Ledger::new(self.files().join("scraps.txt"))
    }
    fn recordings_folder(&self, _: &str) -> Option<PathBuf> {
        Some(self.files())
    }
    fn remember(&mut self, choices: Choices) {
        self.log.borrow_mut().remembered = Some(choices);
    }
    fn open_settings(&mut self) {
        self.log.borrow_mut().lines.push("open settings".to_owned());
    }
    fn open_library(&mut self) {
        self.log.borrow_mut().lines.push("library".to_owned());
    }
}

struct Watch(Shared);

impl Drop for Watch {
    fn drop(&mut self) {
        self.0.borrow_mut().watching = None;
    }
}

pub(super) struct FakeOutput(pub(super) Shared);

impl Output for FakeOutput {
    fn finish(&mut self, shot: Shot, finish: Finish) {
        let mut log = self.0.borrow_mut();
        let crop = shot.document.crop();
        log.finished.push((crop.width, crop.height, finish));
        log.last_shot = Some(shot.base);
        log.lines.push("output".to_owned());
    }
    fn open_card(&mut self) {
        self.0.borrow_mut().lines.push("open card".to_owned());
    }
    fn set_options(&mut self, _: Options) {}
    fn set_appearance(&mut self, _: Appearance) {}
    fn recorded(&mut self, clip: Clip) {
        self.0.borrow_mut().recorded.push(clip);
    }
    fn close_trim(&mut self) -> Option<&'static str> {
        None
    }
    fn download_text_engine(&mut self) {
        self.0.borrow_mut().lines.push("download engine".to_owned());
    }
    fn remove_text_engine(&mut self) -> Result<(), &'static str> {
        self.0.borrow_mut().lines.push("remove engine".to_owned());
        Ok(())
    }
    fn show_text_licences(&mut self) {
        self.0.borrow_mut().lines.push("licences".to_owned());
    }
    fn open_library(&mut self) {
        self.0.borrow_mut().lines.push("output library".to_owned());
    }
}
