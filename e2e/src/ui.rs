//! UI Automation: the windows of one process and their elements by AutomationId.

use std::thread;
use std::time::{Duration, Instant};

use tt_win::focus::Target;
use tt_win::input::{Modifiers, held_modifiers, wait_modifiers_released};
use tt_win::test_support::{chord, click, move_mouse, recovered_releases, type_text};
use tt_win::window_style::{Point, cursor_position};
use uiautomation::patterns::{
    UIExpandCollapsePattern, UIInvokePattern, UILegacyIAccessiblePattern, UISelectionItemPattern,
    UITogglePattern, UIValuePattern, UIWindowPattern,
};
use uiautomation::types::{
    ControlType, Handle, ToggleState, TreeScope, UIProperty, WindowVisualState,
};
use uiautomation::variants::Variant;
use uiautomation::{UIAutomation, UIElement};

use crate::{Desk, TIMEOUT, wait_for, wait_until};

/// How long the windows of a process must have stayed the same.
const SETTLE: Duration = Duration::from_millis(100);

fn automation() -> UIAutomation {
    UIAutomation::new().expect("UI Automation")
}

fn find(
    root: &UIElement,
    scope: TreeScope,
    property: UIProperty,
    value: Variant,
) -> Vec<UIElement> {
    let condition = automation()
        .create_property_condition(property, value, None)
        .expect("condition");
    // an element can vanish while the tree is walked; the caller polls
    root.find_all(scope, &condition).unwrap_or_default()
}

/// The handles of the visible top-level windows of `pid` that `wanted` accepts, front first.
fn handles(pid: u32, wanted: &impl Fn(&winsafe::HWND) -> bool) -> Vec<isize> {
    let mut found = Vec::new();
    let _ = winsafe::EnumWindows(|window| {
        if window.GetWindowThreadProcessId().1 == pid && window.IsWindowVisible() && wanted(&window)
        {
            found.push(window.ptr() as isize);
        }
        true
    });
    found
}

/// [`handles`] as UI Automation windows.
///
/// Found through Win32 and only then given to UI Automation, which would otherwise ask every
/// program on the desktop. A window that closes while it is being asked holds UI Automation up
/// for a minute, so the windows must have stayed the same for a moment first.
fn top_level(pid: u32, wanted: impl Fn(&winsafe::HWND) -> bool) -> Vec<Window> {
    let mut found = handles(pid, &wanted);
    for _ in 0..10 {
        thread::sleep(SETTLE);
        let now = handles(pid, &wanted);
        let same = now == found;
        found = now;
        if same {
            break;
        }
    }
    found
        .into_iter()
        // a window can close in between
        .filter_map(|window| automation().element_from_handle(Handle::from(window)).ok())
        .map(|element| Window { element })
        .collect()
}

/// Whether a visible window with this title exists. UI Automation is not asked, so this is the
/// way to wait for one to close.
pub fn has_window(pid: u32, title: &str) -> bool {
    !handles(pid, &|window| {
        window.GetWindowText().is_ok_and(|t| t == title)
    })
    .is_empty()
}

/// The visible top-level windows of a process.
pub fn windows_of(pid: u32) -> Vec<Window> {
    top_level(pid, |_| true)
}

/// The visible notices of a process.
pub fn notices_of(pid: u32) -> Vec<Window> {
    windows_titled(pid, "TinyToys notice")
}

/// The visible top-level windows of a process with this title.
pub fn windows_titled(pid: u32, title: &str) -> Vec<Window> {
    top_level(pid, |window| {
        window.GetWindowText().is_ok_and(|t| t == title)
    })
}

/// The visible common dialogs (open, save, confirm) of a process, never those of another one.
pub fn dialogs_of(pid: u32) -> Vec<Window> {
    top_level(pid, |window| {
        window.GetClassName().is_ok_and(|class| class == "#32770")
    })
}

/// Every top-level window of the process, hidden ones too: class, title, visibility. For the
/// message of a failed wait.
pub fn window_report(pid: u32) -> Vec<String> {
    let mut report = Vec::new();
    let _ = winsafe::EnumWindows(|window| {
        if window.GetWindowThreadProcessId().1 == pid {
            let class = window.GetClassName().unwrap_or_default();
            let title = window.GetWindowText().unwrap_or_default();
            let visible = window.IsWindowVisible();
            report.push(format!("{class} {title:?} visible={visible}"));
        }
        true
    });
    report
}

/// The taskbar and the flyout of hidden notification icons, both owned by Explorer.
const TASKBAR: &str = "Shell_TrayWnd";
const OVERFLOW: &str = "TopLevelWindowForOverflowXamlIsland";
/// The button's name while the flyout is closed and while it is open.
const SHOW_HIDDEN: [&str; 2] = ["Show Hidden Icons", "Show Hidden Icons Hide"];

fn windows_of_class(class: &str) -> Vec<UIElement> {
    // by handle, for the reason at `top_level`
    winsafe::HWND::FindWindow(Some(winsafe::AtomStr::from_str(class)), None)
        .ok()
        .flatten()
        .filter(|window| window.IsWindowVisible())
        .and_then(|window| {
            let handle = Handle::from(window.ptr() as isize);
            automation().element_from_handle(handle).ok()
        })
        .into_iter()
        .collect()
}

fn named(root: &UIElement, name: &str) -> Vec<Element> {
    let value = Variant::from(name);
    find(root, TreeScope::Descendants, UIProperty::Name, value)
        .into_iter()
        .map(Element)
        .collect()
}

fn press_hidden_icons() {
    for bar in windows_of_class(TASKBAR) {
        for button in SHOW_HIDDEN.iter().flat_map(|name| named(&bar, name)) {
            if let Ok(pattern) = button.0.get_pattern::<UIInvokePattern>() {
                let _ = pattern.invoke();
            }
        }
    }
}

/// Whether the flyout of hidden icons stays open when its button is pressed. Explorer can hang
/// like that; the flyout then no longer shows new icons.
pub(crate) fn hidden_icons_stuck() -> bool {
    if windows_of_class(OVERFLOW).is_empty() {
        return false;
    }
    press_hidden_icons();
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(3) {
        if windows_of_class(OVERFLOW).is_empty() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

/// Notification icons with this tooltip, after opening the flyout of hidden icons if none is
/// on the taskbar itself. Nothing else of the taskbar is read.
pub fn tray_icons(tooltip: &str) -> Vec<Element> {
    let on_taskbar: Vec<Element> = windows_of_class(TASKBAR)
        .iter()
        .flat_map(|bar| named(bar, tooltip))
        .collect();
    if !on_taskbar.is_empty() {
        return on_taskbar;
    }
    if windows_of_class(OVERFLOW).is_empty() {
        press_hidden_icons();
    }
    windows_of_class(OVERFLOW)
        .iter()
        .flat_map(|flyout| named(flyout, tooltip))
        .collect()
}

/// File Explorer windows: handle and title. Nothing inside them is read.
pub fn explorer_windows() -> Vec<Window> {
    windows_of_class("CabinetWClass")
        .into_iter()
        .map(|element| Window { element })
        .collect()
}

pub struct Window {
    element: UIElement,
}

impl Window {
    pub fn class(&self) -> String {
        self.element.get_classname().unwrap_or_default()
    }

    pub fn title(&self) -> String {
        self.element.get_name().unwrap_or_default()
    }

    pub fn handle(&self) -> isize {
        let handle = self
            .element
            .get_native_window_handle()
            .expect("window handle");
        handle.into()
    }

    pub fn target(&self) -> Target {
        Target::from_window(self.handle()).expect("the window is gone")
    }

    pub fn try_element(&self, id: &str) -> Option<Element> {
        let value = Variant::from(id);
        find(
            &self.element,
            TreeScope::Descendants,
            UIProperty::AutomationId,
            value,
        )
        .into_iter()
        .next()
        .map(Element)
    }

    /// Every element whose `accessible-id` starts with `prefix`, in tree order.
    pub fn elements_with_prefix(&self, prefix: &str) -> Vec<Element> {
        let Ok(all) = automation().create_true_condition() else {
            return Vec::new();
        };
        self.element
            .find_all(TreeScope::Descendants, &all)
            .unwrap_or_default()
            .into_iter()
            .filter(|e| e.get_automation_id().is_ok_and(|id| id.starts_with(prefix)))
            .map(Element)
            .collect()
    }

    /// Waits for the element with this `accessible-id`.
    #[track_caller]
    pub fn element(&self, id: &str) -> Element {
        wait_for(&format!("element {id}"), || self.try_element(id))
    }

    /// Waits for the element with this name, for menus, which have no ids.
    #[track_caller]
    pub fn item(&self, name: &str) -> Element {
        wait_for(&format!("item {name}"), || {
            named(&self.element, name).into_iter().next()
        })
    }

    /// The check box with this name; a line of text may carry the same name.
    #[track_caller]
    pub fn checkbox(&self, name: &str) -> Element {
        self.control(name, ControlType::CheckBox)
    }

    /// The text field with this name, which its label carries too.
    #[track_caller]
    pub fn field(&self, name: &str) -> Element {
        self.control(name, ControlType::Edit)
    }

    #[track_caller]
    fn control(&self, name: &str, kind: ControlType) -> Element {
        wait_for(&format!("{kind:?} {name}"), || {
            named(&self.element, name)
                .into_iter()
                .find(|element| element.0.get_control_type().ok() == Some(kind))
        })
    }

    /// Whether some element's name holds `part`, for texts without an id.
    pub fn shows(&self, part: &str) -> bool {
        let automation = automation();
        let Ok(all) = automation.create_true_condition() else {
            return false;
        };
        self.element
            .find_all(TreeScope::Descendants, &all)
            .unwrap_or_default()
            .iter()
            .any(|e| e.get_name().is_ok_and(|name| name.contains(part)))
    }

    pub fn has_item(&self, name: &str) -> bool {
        !named(&self.element, name).is_empty()
    }

    #[track_caller]
    pub fn minimize(&self) {
        self.set_state(WindowVisualState::Minimized);
    }

    #[track_caller]
    pub fn restore(&self) {
        self.set_state(WindowVisualState::Normal);
    }

    #[track_caller]
    fn set_state(&self, state: WindowVisualState) {
        let pattern = self.element.get_pattern::<UIWindowPattern>();
        pattern
            .expect("window pattern")
            .set_window_visual_state(state)
            .expect("window state");
    }

    /// Closes the window through UI Automation, without input.
    pub fn close(&self) {
        if let Ok(pattern) = self.element.get_pattern::<UIWindowPattern>() {
            let _ = pattern.close();
        }
    }

    /// The `accessible-id` of the element with the keyboard focus, or its name without one.
    pub fn focused_id(&self) -> String {
        let element = automation().get_focused_element();
        element
            .map(|e| {
                let id = e.get_automation_id().unwrap_or_default();
                if id.is_empty() {
                    e.get_name().unwrap_or_default()
                } else {
                    id
                }
            })
            .unwrap_or_default()
    }

    /// The value of the element with the keyboard focus.
    pub fn focused_value(&self) -> Option<String> {
        Element(automation().get_focused_element().ok()?).value()
    }

    /// Sets the value of the element with the keyboard focus through UI Automation.
    #[track_caller]
    pub fn set_focused_value(&self, value: &str) {
        let element = automation().get_focused_element().expect("focus");
        let pattern = element.get_pattern::<UIValuePattern>();
        pattern
            .expect("value pattern")
            .set_value(value)
            .expect("value");
    }

    /// Ids, control types and names of every element, for writing scenarios.
    pub fn dump(&self) -> Vec<String> {
        let automation = automation();
        let all = automation.create_true_condition().expect("condition");
        let elements = self
            .element
            .find_all(TreeScope::Descendants, &all)
            .unwrap_or_default();
        elements
            .into_iter()
            .map(|e| {
                format!(
                    "{:?} id={:?} name={:?}",
                    e.get_control_type().ok(),
                    e.get_automation_id().unwrap_or_default(),
                    e.get_name().unwrap_or_default()
                )
            })
            .collect()
    }

    /// Brings the window to the front so that input may be sent to it.
    #[track_caller]
    pub fn activate(&self, desk: &Desk) {
        let target = self.target();
        wait_until("the window to come to the front", || {
            if target.activate() {
                return true;
            }
            // a move to where the pointer already is makes this the last input process
            if let Ok(here) = cursor_position() {
                let _ = move_mouse(&desk.session, here);
            }
            target.activate()
        });
    }

    /// A real key chord to this window; panics unless it is in front and nobody is there.
    #[track_caller]
    pub fn press(&self, desk: &Desk, modifiers: Modifiers, virtual_key: u16) {
        // the last chord's releases may not have been processed yet
        if let Err(error) = wait_modifiers_released(TIMEOUT) {
            panic!("{error} before a chord: {:?}", held_modifiers());
        }
        let repeated = recovered_releases();
        chord(&desk.session, &self.target(), modifiers, virtual_key).expect("key chord");
        assert_eq!(
            recovered_releases(),
            repeated,
            "{modifiers:?} + {virtual_key:#04x} left a modifier down; it had to be released again"
        );
    }

    #[track_caller]
    pub fn type_text(&self, desk: &Desk, text: &str) {
        type_text(&desk.session, &self.target(), text).expect("typing");
    }

    /// A real left click in the middle of the element.
    #[track_caller]
    pub fn click(&self, desk: &Desk, id: &str) {
        let element = self.element(id);
        self.click_element(desk, &element, id);
    }

    /// A real left click in the middle of an element of this window.
    #[track_caller]
    pub fn click_element(&self, desk: &Desk, element: &Element, what: &str) {
        self.activate(desk);
        let start = std::time::Instant::now();
        loop {
            let at = element.middle();
            let clicked = at.map(|at| click(&desk.session, &self.target(), at));
            if matches!(clicked, Some(Ok(()))) {
                return;
            }
            assert!(
                start.elapsed() < TIMEOUT,
                "{what} takes no click: at {:?}, {clicked:?}",
                at.map(|p| (p.x, p.y))
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

pub struct Element(UIElement);

impl Element {
    pub fn name(&self) -> String {
        self.0.get_name().unwrap_or_default()
    }

    /// The accessible description, which says why a disabled control is disabled.
    pub fn description(&self) -> String {
        self.0
            .get_property_value(UIProperty::FullDescription)
            .ok()
            .and_then(|value| value.get_string().ok())
            .unwrap_or_default()
    }

    pub fn is_enabled(&self) -> bool {
        self.0.is_enabled().unwrap_or(false)
    }

    /// The `accessible-id`.
    pub fn id(&self) -> String {
        self.0.get_automation_id().unwrap_or_default()
    }

    /// Left, top, width and height on the screen, in physical pixels.
    pub fn bounds(&self) -> Option<(i32, i32, i32, i32)> {
        let r = self.0.get_bounding_rectangle().ok()?;
        Some((r.get_left(), r.get_top(), r.get_width(), r.get_height()))
    }

    pub fn has_focus(&self) -> bool {
        self.0.has_keyboard_focus().unwrap_or(false)
    }

    pub fn value(&self) -> Option<String> {
        self.0
            .get_pattern::<UIValuePattern>()
            .ok()?
            .get_value()
            .ok()
    }

    pub fn toggled(&self) -> Option<bool> {
        let state = self
            .0
            .get_pattern::<UITogglePattern>()
            .ok()?
            .get_toggle_state()
            .ok()?;
        Some(state == ToggleState::On)
    }

    /// The check mark of a menu entry.
    pub fn checked(&self) -> Option<bool> {
        const STATE_CHECKED: u32 = 0x10;
        let pattern = self.0.get_pattern::<UILegacyIAccessiblePattern>().ok()?;
        Some(pattern.get_state().ok()? & STATE_CHECKED != 0)
    }

    pub fn selected(&self) -> Option<bool> {
        self.0
            .get_pattern::<UISelectionItemPattern>()
            .ok()?
            .is_selected()
            .ok()
    }

    #[track_caller]
    pub fn invoke(&self) {
        let pattern = self
            .0
            .get_pattern::<UIInvokePattern>()
            .expect("invoke pattern");
        pattern.invoke().expect("invoke");
    }

    #[track_caller]
    pub fn toggle(&self) {
        let pattern = self
            .0
            .get_pattern::<UITogglePattern>()
            .expect("toggle pattern");
        pattern.toggle().expect("toggle");
    }

    #[track_caller]
    pub fn select(&self) {
        let pattern = self.0.get_pattern::<UISelectionItemPattern>();
        pattern
            .expect("selection pattern")
            .select()
            .expect("select");
    }

    pub fn expand(&self) -> bool {
        self.0
            .get_pattern::<UIExpandCollapsePattern>()
            .is_ok_and(|pattern| pattern.expand().is_ok())
    }

    pub fn show_context_menu(&self) -> bool {
        self.0.show_context_menu().is_ok()
    }

    fn middle(&self) -> Option<Point> {
        let rect = self.0.get_bounding_rectangle().ok()?;
        (rect.get_width() > 0 && rect.get_height() > 0).then(|| Point {
            x: rect.get_left() + rect.get_width() / 2,
            y: rect.get_top() + rect.get_height() / 2,
        })
    }
}
