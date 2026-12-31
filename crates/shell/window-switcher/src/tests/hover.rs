//! Hovering changes colour and the marker only. The pointer is moved across rows as the real
//! window sees it, and every frame is drawn as the real window repaints: one reused buffer,
//! partial repaint, over a transparent background.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::winit_030::winit::keyboard::NamedKey;
use slint::{ComponentHandle, LogicalPosition, Model, PhysicalSize};
use tt_core::settings::SwitcherLayout;
use tt_core::switcher::{Open, RectF, Snapshot};
use tt_win::window_style::Rect;

use super::fake::{Harness, fake_tabs, snapshot};
use super::render::{load_fixture_icons, tabs_forty, tabs_three, two_browser_windows_fixture};
use crate::system::Screen;
use crate::ui::{SwitcherData, Tokens};

/// One frame of the 60 Hz monitor.
const FRAME: u64 = 16;
/// Longer than the marker's slide, shorter than the tooltip's delay.
const SETTLE: u64 = 300;
/// How long a row may still hold pixels of the marker that has left it.
const MARKER_TRAIL: u64 = 200;

struct Clocked(Rc<MinimalSoftwareWindow>, Rc<Cell<Duration>>);

impl Platform for Clocked {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
    fn duration_since_start(&self) -> Duration {
        self.1.get()
    }
}

struct Desk {
    screen: Rc<MinimalSoftwareWindow>,
    clock: Rc<Cell<Duration>>,
    epoch: std::time::Instant,
    h: Harness,
    size: (usize, usize),
    /// The one buffer the window keeps drawing into.
    frame: Vec<PremultipliedRgbaColor>,
}

/// A row in window coordinates, which are physical px at 100 %.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Row {
    key: (bool, usize),
    rect: RectF,
}

impl Desk {
    fn new(layout: SwitcherLayout, windows: Snapshot, dark: bool) -> Self {
        let screen = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
        let clock = Rc::new(Cell::new(Duration::ZERO));
        slint::platform::set_platform(Box::new(Clocked(screen.clone(), clock.clone())))
            .expect("a new thread");
        let h = Harness::on_this_platform(windows);
        let epoch = h.fake.now.get();
        h.host.layout.set(layout);
        h.host.dark.set(dark);
        h.fake.screen.set(Screen {
            work: Rect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1032,
            },
            scale: 1.0,
        });
        h.press(Open::Pinned);
        h.ready();
        h.opening().ui.global::<Tokens<'_>>().set_glass(true);
        load_fixture_icons(&h);
        let data_size = {
            let opening = h.opening();
            let data = opening.ui.global::<SwitcherData<'_>>();
            (data.get_width() as usize, data.get_height() as usize)
        };
        screen.set_size(PhysicalSize::new(data_size.0 as u32, data_size.1 as u32));
        Self {
            screen,
            clock,
            epoch,
            h,
            size: data_size,
            frame: vec![PremultipliedRgbaColor::default(); data_size.0 * data_size.1],
        }
    }

    fn wait(&mut self, millis: u64) {
        let mut left = millis;
        while left > 0 {
            let step = left.min(FRAME);
            left -= step;
            let at = self.clock.get() + Duration::from_millis(step);
            self.clock.set(at);
            self.h.fake.now.set(self.epoch + at);
            slint::platform::update_timers_and_animations();
            self.draw();
        }
    }

    fn draw(&mut self) {
        let (frame, width) = (&mut self.frame, self.size.0);
        self.screen.draw_if_needed(|renderer| {
            renderer.render(frame, width);
        });
    }

    /// As winit reports it: to the switcher and to Slint's own hover.
    fn pointer(&mut self, x: f32, y: f32) {
        self.h.pointer_move(x, y);
        let position = LogicalPosition::new(x, y);
        self.h
            .opening()
            .ui
            .window()
            .dispatch_event(WindowEvent::PointerMoved { position });
    }

    fn tabs(&self) -> Vec<Row> {
        let opening = self.h.opening();
        let data = opening.ui.global::<SwitcherData<'_>>();
        let height = data.get_tab_row_height();
        data.get_tabs()
            .iter()
            .enumerate()
            .filter(|(_, tab)| tab.shown)
            .map(|(index, tab)| Row {
                key: (true, index),
                rect: RectF {
                    x: tab.x,
                    y: tab.y,
                    width: tab.width,
                    height,
                },
            })
            .collect()
    }

    fn window_rows(&self) -> Vec<Row> {
        let opening = self.h.opening();
        let data = opening.ui.global::<SwitcherData<'_>>();
        let columns = data.get_layout_mode() == 3;
        let height = if columns {
            data.get_row_height()
        } else {
            data.get_child_row_height()
        };
        data.get_items()
            .iter()
            .enumerate()
            .filter(|(_, row)| row.shown)
            .map(|(index, row)| Row {
                key: (false, index),
                rect: RectF {
                    x: row.x,
                    y: row.y,
                    width: row.width,
                    height,
                },
            })
            .collect()
    }

    /// The window in use is the second one; in `Columns` the first shows tabs too.
    fn tabs_of_the_window_in_use(&self) -> Vec<Row> {
        let second = self.window_rows()[1].rect;
        self.tabs()
            .into_iter()
            .filter(|tab| tab.rect.y > second.y)
            .collect()
    }

    fn selected_row(&self) -> Option<Row> {
        let opening = self.h.opening();
        let data = opening.ui.global::<SwitcherData<'_>>();
        let tab = self.tabs().into_iter().find(|r| {
            data.get_tabs()
                .row_data(r.key.1)
                .is_some_and(|t| t.selected)
        });
        tab.or_else(|| {
            self.window_rows().into_iter().find(|r| {
                data.get_items()
                    .row_data(r.key.1)
                    .is_some_and(|i| i.selected)
            })
        })
    }

    /// The preview's caption in `List`, which names the selected window.
    fn caption(&self) -> Option<RectF> {
        let opening = self.h.opening();
        let data = opening.ui.global::<SwitcherData<'_>>();
        (data.get_layout_mode() == 0).then(|| RectF {
            x: data.get_caption_x(),
            y: data.get_caption_y(),
            width: data.get_caption_width(),
            height: 48.0,
        })
    }

    /// Where the text of `row` is: the pixels that stand out from the row's own ground.
    fn ink(&self, row: RectF) -> Vec<(usize, usize)> {
        let light = |p: PremultipliedRgbaColor| {
            let grey = (u32::from(p.red) + u32::from(p.green) + u32::from(p.blue)) / 3;
            // over mid grey, as what shows through the glass
            (grey + (255 - u32::from(p.alpha)) / 2) as i32
        };
        // clear of the marker bar at the left and of the rim all round
        let xs = (row.x as usize + 8)..(row.x + row.width) as usize - 3;
        let ys = (row.y as usize + 3)..(row.y + row.height) as usize - 3;
        let at = |x: usize, y: usize| light(self.frame[y * self.size.0 + x]);
        let mut counts = [0usize; 256];
        for y in ys.clone() {
            for x in xs.clone() {
                counts[at(x, y).clamp(0, 255) as usize] += 1;
            }
        }
        let ground = (0..256).max_by_key(|&v| counts[v]).unwrap_or(0) as i32;
        // half way from the ground to the darkest (or lightest) pixel: the same coverage of a
        // glyph whatever lies behind it
        let strongest = ys
            .clone()
            .flat_map(|y| xs.clone().map(move |x| (x, y)))
            .map(|(x, y)| (at(x, y) - ground).abs())
            .max()
            .unwrap_or(0);
        let mut ink = Vec::new();
        for y in ys {
            for x in xs.clone() {
                if (at(x, y) - ground).abs() * 2 > strongest {
                    ink.push((x, y));
                }
            }
        }
        ink
    }

    fn thumbnails(&self) -> usize {
        self.h
            .log()
            .iter()
            .filter(|line| {
                ["preview", "unpreview", "update", "hide", "opacity"]
                    .iter()
                    .any(|start| line.starts_with(start))
            })
            .count()
    }

    /// Sweeps the pointer down `rows` and back, pixel by pixel across the gaps, four pixels a
    /// frame. No pixel may change except where the marker goes, and the rows never move.
    fn sweep(&mut self, label: &str, rows: &[Row], caption_follows: bool) {
        assert!(rows.len() >= 2, "{label}: too few rows");
        let x = rows[0].rect.x + rows[0].rect.width * 0.5;
        let centre = |r: &Row| r.rect.y + r.rect.height * 0.5;
        // arm the pointer on the first row and let everything come to rest
        self.pointer(x - 8.0, centre(&rows[0]));
        self.pointer(x, centre(&rows[0]));
        self.wait(SETTLE);
        let (tabs, windows) = (self.tabs(), self.window_rows());
        let ink: Vec<_> = rows.iter().map(|r| self.ink(r.rect)).collect();
        let (top, bottom) = (
            centre(&rows[0]) as i32,
            centre(&rows[rows.len() - 1]) as i32,
        );
        let mut trail: Vec<(u64, RectF)> = vec![(0, rows[0].rect)];
        let mut now = 0u64;
        let path = (top..=bottom)
            .step_by(4)
            .chain((top..=bottom).rev().step_by(4));
        for y in path {
            let before = self.frame.clone();
            self.pointer(x, y as f32);
            now += FRAME;
            let selected = self.selected_row().expect("a selection").rect;
            assert!(
                rows.iter().any(|r| r.rect == selected),
                "{label} y={y}: selected {selected:?} is outside the sweep {rows:?}"
            );
            trail.push((now, selected));
            self.wait(FRAME);
            // the marker is between the rows selected lately
            trail.retain(|&(at, _)| at + MARKER_TRAIL >= now);
            let span_top = trail.iter().map(|(_, r)| r.y).fold(f32::MAX, f32::min);
            let span_bottom = trail
                .iter()
                .map(|(_, r)| r.y + r.height)
                .fold(0.0, f32::max);
            let marker = RectF {
                x: selected.x - 1.0,
                y: span_top - 1.0,
                width: selected.width + 2.0,
                height: span_bottom - span_top + 2.0,
            };
            let mut allowed = vec![marker];
            if caption_follows {
                allowed.extend(self.caption());
            }
            for (i, (a, b)) in before.iter().zip(&self.frame).enumerate() {
                if rgba(a) == rgba(b) {
                    continue;
                }
                let (px, py) = ((i % self.size.0) as f32, (i / self.size.0) as f32);
                assert!(
                    allowed.iter().any(|r| px >= r.x
                        && px < r.x + r.width
                        && py >= r.y
                        && py < r.y + r.height),
                    "{label} y={y}: pixel {px},{py} changed outside the marker {marker:?}"
                );
            }
            assert_eq!(self.tabs(), tabs, "{label} y={y}: tab rows moved");
            assert_eq!(
                self.window_rows(),
                windows,
                "{label} y={y}: window rows moved"
            );
        }
        // selected or not, the text of every row is where it was, as heavy as it was
        for index in [rows.len() - 1, 1, 0] {
            self.pointer(x, centre(&rows[index]));
            self.wait(SETTLE);
            for (row, was) in rows.iter().zip(&ink) {
                let is = self.ink(row.rect);
                let moved = is.iter().filter(|p| !was.contains(p)).count()
                    + was.iter().filter(|p| !is.contains(p)).count();
                assert!(
                    moved * 8 <= was.len(),
                    "{label}: text of row {:?} changed: {moved} of {} px",
                    row.key,
                    was.len()
                );
            }
        }
    }

    /// The open column or folded group with both browser windows' tabs read.
    fn browser(layout: SwitcherLayout, dark: bool) -> Self {
        let mut desk = Self::new(layout, two_browser_windows_fixture(), dark);
        desk.wait(120);
        desk.h.deliver_tabs(2, tabs_forty());
        desk.wait(120);
        desk.h.deliver_tabs(1, tabs_three());
        desk.wait(600);
        desk
    }
}

fn rgba(p: &PremultipliedRgbaColor) -> [u8; 4] {
    [p.red, p.green, p.blue, p.alpha]
}

fn same(a: &[PremultipliedRgbaColor], b: &[PremultipliedRgbaColor]) -> bool {
    a.iter().map(rgba).eq(b.iter().map(rgba))
}

fn on_a_thread(run: impl FnOnce() + Send + 'static) {
    std::thread::spawn(run).join().expect("swept");
}

/// Four windows of one app and one of another, none with tabs.
fn one_app() -> Snapshot {
    snapshot(&[
        (1, "Editor", "routes.ts"),
        (
            2,
            "Editor",
            "MapView.tsx with a rather long name that wraps in a column",
        ),
        (3, "Editor", "settings.json"),
        (4, "Editor", "README.md"),
        (5, "Mail", "Inbox"),
    ])
}

#[test]
fn moving_across_the_tabs_of_one_window_repaints_the_marker_only() {
    for layout in [
        SwitcherLayout::Columns,
        SwitcherLayout::List,
        SwitcherLayout::Compact,
    ] {
        for dark in [false, true] {
            on_a_thread(move || {
                let mut desk = Desk::browser(layout, dark);
                // the window in use is the second one; its eight visible tabs
                let selected = desk.tabs_of_the_window_in_use();
                let thumbnails = desk.thumbnails();
                desk.sweep(&format!("{layout:?} dark={dark}"), &selected, false);
                assert_eq!(desk.thumbnails(), thumbnails, "{layout:?}: thumbnails");
            });
        }
    }
}

/// The keyboard leaves the first window's long tab list open; pointing at the window under
/// it must not fold that list and pull the pointed row away.
#[test]
fn pointing_at_a_lower_window_leaves_everything_above_where_it_is() {
    for layout in [
        SwitcherLayout::Columns,
        SwitcherLayout::List,
        SwitcherLayout::Compact,
    ] {
        on_a_thread(move || {
            let mut desk = Desk::new(layout, two_browser_windows_fixture(), false);
            desk.wait(120);
            desk.h.deliver_tabs(2, tabs_forty());
            desk.wait(120);
            desk.h.deliver_tabs(1, tabs_forty());
            desk.wait(600);
            // up from the second window's row into the first window's tabs
            desk.h.key(NamedKey::ArrowUp);
            desk.wait(600);
            let windows = desk.window_rows();
            let pointed = windows[1].rect;
            let above = |desk: &Desk| -> Vec<Row> {
                let mut rows = desk.tabs();
                rows.retain(|t| t.rect.y < pointed.y);
                rows
            };
            let tabs = above(&desk);
            assert!(tabs.len() > 3, "{layout:?}: the long list is not open");
            let x = pointed.x + pointed.width * 0.5;
            desk.pointer(x - 8.0, pointed.y + 8.0);
            desk.pointer(x, pointed.y + 8.0);
            desk.wait(SETTLE);
            assert_eq!(desk.selected_row(), Some(windows[1]), "{layout:?}");
            assert_eq!(desk.window_rows()[..2], windows[..2], "{layout:?}");
            let rects = |rows: &[Row]| rows.iter().map(|r| r.rect).collect::<Vec<_>>();
            assert_eq!(rects(&above(&desk)), rects(&tabs), "{layout:?}");
        });
    }
}

#[test]
fn moving_across_the_windows_of_one_app_repaints_the_marker_only() {
    for layout in [
        SwitcherLayout::Columns,
        SwitcherLayout::List,
        SwitcherLayout::Compact,
    ] {
        for dark in [false, true] {
            on_a_thread(move || {
                let mut desk = Desk::new(layout, one_app(), dark);
                desk.wait(600);
                let rows: Vec<Row> = desk.window_rows().into_iter().take(4).collect();
                // the preview follows the window, so only the other columns stay untouched
                desk.sweep(&format!("{layout:?} dark={dark}"), &rows, true);
            });
        }
    }
}

/// The tooltip comes to a resting pointer, not to one on its way past.
#[test]
fn the_tooltip_waits_for_the_pointer_to_rest() {
    on_a_thread(|| {
        let mut desk = Desk::new(
            SwitcherLayout::Columns,
            two_browser_windows_fixture(),
            false,
        );
        desk.wait(120);
        // only a title that is cut has a tooltip
        let long = "A title that is far too long for a row of one column ".repeat(4);
        let titles = [
            (long.as_str(), true),
            ("b", false),
            ("c", false),
            ("d", false),
        ];
        desk.h.deliver_tabs(2, fake_tabs(&titles, false));
        desk.wait(600);
        let tabs = desk.tabs_of_the_window_in_use();
        let row = tabs[0].rect;
        let x = row.x + row.width * 0.5;
        desk.pointer(x - 8.0, row.y + 12.0);
        desk.pointer(x, row.y + 12.0);
        desk.wait(SETTLE);
        let resting_shortly = desk.frame.clone();
        desk.wait(600);
        assert!(!same(&desk.frame, &resting_shortly), "no tooltip");
        desk.pointer(x, row.y + 38.0);
        desk.wait(SETTLE);
        let below = desk.ink(tabs[3].rect);
        desk.wait(FRAME);
        assert_eq!(desk.ink(tabs[3].rect), below);
    });
}

/// An app of one window has no group to unfold: its tabs lie right under its line, for the
/// keys and for the pointer, and no tooltip covers them.
#[test]
fn an_app_of_one_window_opens_its_tabs_in_the_lists() {
    for layout in [SwitcherLayout::List, SwitcherLayout::Compact] {
        on_a_thread(move || {
            let long = "Research on the cost of coding agents, with many more words ".repeat(3);
            let windows = snapshot(&[
                (1, "Editor", "main.rs"),
                (2, "msedge", &long),
                (3, "chrome", &long),
                (4, "Mail", "Inbox"),
            ]);
            let mut desk = Desk::new(layout, windows, false);
            let line = |desk: &Desk, app: usize| {
                let opening = desk.h.opening();
                let data = opening.ui.global::<SwitcherData<'_>>();
                let row = data.get_fold_apps().row_data(app).expect("an app");
                assert!(row.shown, "{layout:?}");
                (row.x + row.width * 0.5, row.y, data.get_row_height())
            };
            // the window in use before is selected at opening
            desk.wait(120);
            assert!(desk.h.deliver_tabs(2, tabs_three()));
            desk.wait(600);
            let (_, y, height) = line(&desk, 1);
            let tabs = desk.tabs();
            assert_eq!(tabs.len(), 3, "{layout:?}: by the keys");
            assert!(tabs.iter().all(|t| t.rect.y >= y + height), "{layout:?}");
            assert!(line(&desk, 2).1 > tabs[2].rect.y, "{layout:?}");

            let (x, y, _) = line(&desk, 2);
            desk.pointer(x - 8.0, y + 10.0);
            desk.pointer(x, y + 10.0);
            desk.wait(200);
            assert!(desk.h.deliver_tabs(3, tabs_three()));
            desk.wait(SETTLE);
            assert_eq!(line(&desk, 2).1, y, "{layout:?}: the pointed line moved");
            let below = desk.tabs().iter().filter(|t| t.rect.y > y).count();
            assert_eq!(below, 3, "{layout:?}: by the pointer");
            let without = desk.frame.clone();
            desk.wait(700);
            assert!(same(&desk.frame, &without), "{layout:?}: a tooltip");
        });
    }
}
