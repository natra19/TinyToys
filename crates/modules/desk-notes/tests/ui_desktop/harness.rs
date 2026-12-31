//! The Slint event loop on its own thread, note windows on it, and UI Automation to find their
//! parts.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use desk_notes::windows::{AllNotesWindow, Guard, NoteEvent, NoteView, NoteWindow, Row};
use slint::winit_030::SlintEvent;
use slint::winit_030::winit::event_loop::EventLoop;
use slint::winit_030::winit::platform::windows::{
    EventLoopBuilderExtWindows, WindowAttributesExtWindows,
};
use slint::winit_030::winit::window::WindowAttributes;
use tt_core::notes::NoteColor;
use tt_core::notes::place::Rect;
use tt_core::{Appearance, Rgb};
use tt_ui::{ToolWindow, creating_tool_window};
use tt_win::focus::Target;
use tt_win::test_support::{DesktopSession, click, pump_until};
use tt_win::window_style::{Point, monitor_at, window_rect};
use uiautomation::types::{Handle, TreeScope, UIProperty};
use uiautomation::variants::Variant;
use uiautomation::{UIAutomation, UIElement};

pub(crate) const PATIENCE: Duration = Duration::from_secs(5);

thread_local! {
    static NOTES: RefCell<HashMap<u32, NoteWindow>> = RefCell::default();
    static LIST: RefCell<Option<AllNotesWindow>> = RefCell::default();
}

fn attributes(attributes: WindowAttributes) -> WindowAttributes {
    match creating_tool_window() {
        Some(ToolWindow::Active) => attributes.with_skip_taskbar(true),
        Some(ToolWindow::Inactive) => attributes.with_skip_taskbar(true).with_active(false),
        None => attributes,
    }
}

/// Starts the UI thread once per process.
fn start() {
    static READY: OnceLock<()> = OnceLock::new();
    READY.get_or_init(|| {
        let (ready, wait) = mpsc::channel();
        thread::spawn(move || {
            let mut builder = EventLoop::<SlintEvent>::with_user_event();
            builder.with_any_thread(true);
            slint::BackendSelector::new()
                .with_winit_event_loop_builder(builder)
                .with_winit_window_attributes_hook(attributes)
                .select()
                .expect("backend");
            let _ = slint::invoke_from_event_loop(move || {
                let _ = ready.send(());
            });
            slint::run_event_loop_until_quit().expect("event loop");
        });
        // the first job waits until the backend is chosen and the loop runs
        let _ = wait.recv_timeout(Duration::from_millis(200));
        thread::sleep(Duration::from_millis(300));
    });
}

/// Runs `job` on the UI thread and waits for its result.
pub(crate) fn on_ui<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> T {
    start();
    let (sender, receiver) = mpsc::channel();
    slint::invoke_from_event_loop(move || {
        let _ = sender.send(job());
    })
    .expect("event loop");
    receiver
        .recv_timeout(PATIENCE)
        .expect("the UI thread answers")
}

pub(crate) fn appearance(dark: bool) -> Appearance {
    Appearance {
        dark,
        accent: Rgb(0, 0x5f, 0xb8),
        high_contrast: None,
    }
}

/// Physical pixels of a logical length on the primary monitor.
pub(crate) fn px(logical: i32) -> i32 {
    // the process is aware of the scale only once the windowing library runs
    start();
    let dpi = monitor_at(Point { x: 0, y: 0 }).map_or(96, |m| m.dpi);
    logical * dpi as i32 / 96
}

pub(crate) fn view(text: &str, at: (i32, i32), size: (i32, i32)) -> NoteView {
    NoteView {
        text: text.into(),
        color: NoteColor::Straw,
        text_size: 14,
        pinned: false,
        rolled: false,
        rect: Rect {
            x: at.0,
            y: at.1,
            width: px(size.0),
            height: px(size.1),
        },
        editing: false,
        activate: true,
        not_saved: false,
    }
}

fn guard() -> Guard {
    Rc::new(|run| run())
}

/// A note that is destroyed when dropped.
pub(crate) struct Note {
    key: u32,
    pub handle: isize,
    events: Receiver<NoteEvent>,
}

impl Drop for Note {
    fn drop(&mut self) {
        let key = self.key;
        on_ui(move || drop(NOTES.with_borrow_mut(|notes| notes.remove(&key))));
        thread::sleep(Duration::from_millis(100));
    }
}

fn wait_handle(ask: impl Fn() -> Option<isize>) -> isize {
    let mut handle = None;
    let found = pump_until(PATIENCE, || {
        handle = ask();
        handle.is_some()
    });
    assert!(found, "no native window");
    // the styles and the place follow
    thread::sleep(Duration::from_millis(500));
    handle.expect("checked")
}

pub(crate) fn open(view: NoteView, dark: bool) -> Note {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let key = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let (sender, events): (Sender<NoteEvent>, _) = mpsc::channel();
    on_ui(move || {
        let note = NoteWindow::open(view, &appearance(dark), guard(), move |event| {
            let _ = sender.send(event);
        })
        .expect("a note window");
        NOTES.with_borrow_mut(|notes| notes.insert(key, note));
    });
    let handle = wait_handle(|| {
        on_ui(move || NOTES.with_borrow(|n| n.get(&key).and_then(NoteWindow::window_id)))
    });
    Note {
        key,
        handle,
        events,
    }
}

impl Note {
    pub(crate) fn target(&self) -> Target {
        Target::from_window(self.handle).expect("the note")
    }

    /// Waits for an event that `wanted` accepts; returns what came before it too.
    pub(crate) fn wait(&self, wanted: impl Fn(&NoteEvent) -> bool) -> Option<NoteEvent> {
        let deadline = std::time::Instant::now() + PATIENCE;
        while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
            match self.events.recv_timeout(left) {
                Ok(event) if wanted(&event) => return Some(event),
                Ok(_) => {}
                Err(_) => break,
            }
        }
        None
    }

    pub(crate) fn clear_events(&self) {
        thread::sleep(Duration::from_millis(400));
        while self.events.try_recv().is_ok() {}
    }

    pub(crate) fn last_text(&self) -> String {
        thread::sleep(Duration::from_millis(400));
        let mut last = String::new();
        while let Ok(event) = self.events.try_recv() {
            if let NoteEvent::TextChanged(text) = event {
                last = text;
            }
        }
        last
    }

    /// The centre of the element with this id, in physical screen pixels.
    pub(crate) fn centre(&self, id: &str) -> Point {
        centre(&element(self.handle, UIProperty::AutomationId, id))
    }

    pub(crate) fn click(&self, session: &DesktopSession, id: &str) {
        click(session, &self.target(), self.centre(id)).expect("click");
        thread::sleep(Duration::from_millis(300));
    }

    pub(crate) fn rect(&self) -> tt_win::window_style::Rect {
        window_rect(self.handle).expect("rect")
    }
}

pub(crate) fn element(window: isize, property: UIProperty, value: &str) -> UIElement {
    let automation = UIAutomation::new().expect("UI Automation");
    let root = automation
        .element_from_handle(Handle::from(window))
        .expect("the window");
    let condition = automation
        .create_property_condition(property, Variant::from(value), None)
        .expect("condition");
    let mut found = None;
    pump_until(PATIENCE, || {
        found = root.find_first(TreeScope::Descendants, &condition).ok();
        found.is_some()
    });
    found.unwrap_or_else(|| panic!("no element {value}"))
}

pub(crate) fn centre(element: &UIElement) -> Point {
    let rect = element.get_bounding_rectangle().expect("bounds");
    Point {
        x: (rect.get_left() + rect.get_right()) / 2,
        y: (rect.get_top() + rect.get_bottom()) / 2,
    }
}

/// A window of this process by its title, such as a menu.
pub(crate) fn window_titled(title: &str) -> isize {
    let automation = UIAutomation::new().expect("UI Automation");
    let root = automation.get_root_element().expect("desktop");
    let condition = automation
        .create_property_condition(UIProperty::Name, Variant::from(title), None)
        .expect("condition");
    wait_handle(|| {
        let all = root.find_all(TreeScope::Children, &condition).ok()?;
        all.into_iter()
            .filter(|e| e.get_process_id().ok() == Some(std::process::id()))
            .find_map(|e| e.get_native_window_handle().ok())
            .map(|handle| {
                let value: isize = handle.into();
                value
            })
    })
}

pub(crate) struct List {
    pub handle: isize,
}

impl Drop for List {
    fn drop(&mut self) {
        on_ui(|| drop(LIST.with_borrow_mut(Option::take)));
    }
}

pub(crate) fn open_list(rows: Vec<Row>, trash: Vec<Row>, dark: bool) -> List {
    let (sender, _) = mpsc::channel();
    on_ui(move || {
        let list = AllNotesWindow::open(&appearance(dark), guard(), move |event| {
            let _ = sender.send(event);
        })
        .expect("All notes");
        list.set_rows(rows);
        list.set_trash(trash, 30);
        LIST.with_borrow_mut(|held| *held = Some(list));
    });
    let handle = window_titled("All notes - Desk Notes");
    List { handle }
}
