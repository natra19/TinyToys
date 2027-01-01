//! The states of the window through the real software renderer, with invented windows.
//! `TT_SHOTS=<folder>` also writes them as PNG files, composed over `TT_BACKDROPS` (captures
//! of the real Acrylic) and a colourful picture. Windows draws the previews, so the pictures
//! hold a made-up page in their place.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::winit_030::winit::keyboard::NamedKey;
use slint::{ComponentHandle, Model, PhysicalSize};
use tt_core::switcher::{Open, Snapshot, app_identity};
use tt_ui::pictures;
use tt_win::process::Icon;
use tt_win::window_style::Rect;
use tt_win::windows_list::WindowState;

use super::fake::{Harness, snapshot};
use crate::system::{Loaded, Screen};
use crate::ui::{SwitcherData, Tokens};

mod backdrop;

struct Headless(Rc<MinimalSoftwareWindow>, Cell<Duration>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }

    // time passes between frames, so that fades are over in the picture
    fn duration_since_start(&self) -> Duration {
        let next = self.1.get() + Duration::from_millis(100);
        self.1.set(next);
        next
    }
}

/// The design's made-up desktop: apps and their titles.
const APPS: [(&str, &str); 8] = [
    (
        "Visual Studio Code",
        "routes.ts · atlas|MapView.tsx · shoreline|settings.json · studio|Header.tsx · studio|README.md · atlas|theme.css · shoreline",
    ),
    (
        "Microsoft Edge",
        "Lakes of the Alps • Field Journal|Rail passes for Switzerland|Alpine trails • OpenStreetMap|Weather in Lucerne|Weekend reading list|Zurich airport transfers",
    ),
    (
        "File Explorer",
        "Trip photos|Downloads|Atlas assets|Invoices|Camera roll",
    ),
    (
        "Excel",
        "Travel budget.xlsx|Mileage log.xlsx|Quarterly forecast.xlsx|Bookings.xlsx",
    ),
    (
        "Notion",
        "Editorial calendar|Alpine field notes|Design review|Packing list",
    ),
    (
        "Outlook",
        "Inbox • Studio|Re: Photo permissions|Draft • Itinerary|Train reservations",
    ),
    (
        "Word",
        "Travel guide.docx|Project brief.docx|Release notes.docx",
    ),
    (
        "Teams",
        "Studio chat|Weekly planning|Báo cáo doanh thu quý 4 - Chi nhánh Đà Nẵng và miền Trung",
    ),
];
const MINIMIZED: [&str; 3] = ["Downloads", "Mileage log.xlsx", "Weather in Lucerne"];
const ELEVATED: &str = "settings.json · studio";

/// `each[a]` windows of app `a`, the Edge page in front being the previous window.
fn desktop(each: [usize; 8]) -> Snapshot {
    let mut list: Vec<(isize, &str, String)> = Vec::new();
    for ((app, titles), count) in APPS.iter().zip(each) {
        let mut titles = titles.split('|');
        for i in 0..count {
            let title = match titles.next() {
                Some(title) => title.to_owned(),
                None => format!("Meeting notes {i} • {app}"),
            };
            list.push((list.len() as isize + 1, app, title));
        }
    }
    let refs: Vec<(isize, &str, &str)> = list.iter().map(|w| (w.0, w.1, w.2.as_str())).collect();
    let mut snapshot = snapshot(&refs);
    for window in &mut snapshot.windows {
        window.minimized = MINIMIZED.contains(&window.title.as_str());
        window.elevated = window.title == ELEVATED;
    }
    snapshot
}

fn twelve() -> Snapshot {
    desktop([3, 3, 2, 2, 1, 1, 0, 0])
}

/// A flat square with a white dot, one colour per app.
fn icon(of: usize) -> Icon {
    let colors = [
        [122, 94, 168],
        [63, 123, 182],
        [185, 138, 38],
        [194, 99, 90],
        [91, 100, 115],
        [63, 138, 112],
        [54, 127, 150],
        [111, 127, 44],
    ];
    let color: [u8; 3] = colors[of % colors.len()];
    let size = 64i32;
    let rgba = (0..size * size)
        .flat_map(|at| {
            let (x, y) = (at % size - 32, at / size - 32);
            let inside = x.abs() < 28 && y.abs() < 28;
            let dot = x * x + y * y < 100;
            let [r, g, b] = if dot { [255; 3] } else { color };
            [r, g, b, if inside { 255 } else { 0 }]
        })
        .collect();
    Icon {
        width: 64,
        height: 64,
        rgba,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Light,
    Dark,
    /// Without transparency effects.
    SolidLight,
    SolidDark,
    ContrastDark,
    ContrastLight,
}

impl Look {
    fn name(self) -> &'static str {
        match self {
            Look::Light => "light",
            Look::Dark => "dark",
            Look::SolidLight => "solid-light",
            Look::SolidDark => "solid-dark",
            Look::ContrastDark => "contrast-dark",
            Look::ContrastLight => "contrast-light",
        }
    }
}

struct Shot {
    screen: Rc<MinimalSoftwareWindow>,
    h: Harness,
    look: Look,
    scale: f32,
}

impl Shot {
    /// On a 1920 x 1080 screen at 100 %, or at 150 %.
    fn new(windows: Snapshot, look: Look, open: Open, scale: f32) -> Self {
        Self::new_layout(crate::SwitcherLayout::List, windows, look, open, scale)
    }

    fn new_layout(
        layout: crate::SwitcherLayout,
        windows: Snapshot,
        look: Look,
        open: Open,
        scale: f32,
    ) -> Self {
        let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(screen.clone(), Cell::default())))
            .expect("a new thread");
        let h = Harness::on_this_platform(windows);
        h.host.layout.set(layout);
        h.host
            .dark
            .set(matches!(look, Look::Dark | Look::SolidDark));
        h.host
            .contrast
            .set(matches!(look, Look::ContrastDark | Look::ContrastLight));
        h.host.light_contrast.set(look == Look::ContrastLight);
        h.fake.motion.set(false);
        h.fake.screen.set(Screen {
            work: Rect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1032,
            },
            scale,
        });
        screen.dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        });
        h.press(open);
        h.ready();
        if open != Open::Pinned {
            h.advance(300);
        }
        h.opening()
            .ui
            .global::<Tokens<'_>>()
            .set_glass(matches!(look, Look::Light | Look::Dark));
        let shot = Self {
            screen,
            h,
            look,
            scale,
        };
        shot.load_icons();
        shot
    }

    fn load_icons(&self) {
        let identities: Vec<String> = {
            let windows = self.h.fake.windows.borrow();
            let windows = &windows.as_ref().expect("windows").windows;
            windows.iter().map(app_identity).collect()
        };
        let Some(deliver) = self.h.fake.deliver.borrow_mut().take() else {
            return;
        };
        let sizes = self
            .h
            .fake
            .icon_sizes
            .get()
            .unwrap_or(crate::system::IconSizes {
                row: 22,
                caption: 40,
                preview: 64,
            });
        let variant = |base: &Icon, size: u32| {
            let rgba =
                tt_core::resample::resize_rgba(&base.rgba, (base.width, base.height), (size, size))
                    .unwrap_or_else(|| base.rgba.clone());
            let resized = Icon {
                width: size,
                height: size,
                rgba,
            };
            let shadow = pictures::contact_shadow(&resized.rgba, resized.width, resized.height);
            crate::system::SizedIcon {
                icon: resized,
                shadow,
            }
        };
        for identity in identities {
            let of = APPS
                .iter()
                .position(|app| identity.ends_with(&format!("{}.exe", app.0.to_lowercase())));
            let base = icon(of.unwrap_or(0));
            deliver(Loaded::Icon(Box::new(crate::system::IconSet {
                identity,
                row: variant(&base, sizes.row),
                caption: variant(&base, sizes.caption),
                preview: variant(&base, sizes.preview),
            })));
        }
        self.h
            .opening()
            .ui
            .global::<SwitcherData<'_>>()
            .invoke_loaded();
    }

    fn draw(&self, name: &str) {
        let ui = self.h.opening().ui.clone_strong();
        let data = ui.global::<SwitcherData<'_>>();
        let px = |v: f32| (v * self.scale).round() as u32;
        let size = (px(data.get_width()), px(data.get_height()));
        self.screen.set_size(PhysicalSize::new(size.0, size.1));
        let mut frame = vec![PremultipliedRgbaColor::default(); (size.0 * size.1) as usize];
        // change handlers and layout settle over a few turns
        for _ in 0..3 {
            self.h.advance(200);
            slint::platform::update_timers_and_animations();
            self.screen.request_redraw();
            self.screen.draw_if_needed(|renderer| {
                renderer.render(&mut frame, size.0 as usize);
            });
        }
        let first = frame[0];
        assert!(
            frame
                .iter()
                .any(|p| (p.red, p.alpha) != (first.red, first.alpha)),
            "{name} is blank"
        );
        // the padding holds the window background alone: nothing on light glass, the even
        // tint on dark glass, opaque without glass
        let bare = frame[(px(4.0) * size.0 + px(4.0)) as usize].alpha;
        let back = ui.global::<Tokens<'_>>().get_glass_back().alpha();
        assert_eq!(bare, back, "{name}: the window background");
        if name.is_empty() {
            return;
        }
        let page = data.get_preview_live().then(|| {
            [
                px(data.get_preview_x()),
                px(data.get_preview_y()),
                px(data.get_preview_width()),
                px(data.get_preview_height()),
            ]
        });
        let rows: Vec<[u32; 4]> = data
            .get_items()
            .iter()
            .filter(|row| row.shown)
            .map(|row| {
                [
                    px(row.x),
                    px(row.y),
                    px(row.width),
                    px(data.get_row_height()),
                ]
            })
            .collect();
        backdrop::save(
            &format!("{name}-{}", self.look.name()),
            &frame,
            size,
            page,
            &rows,
        );
    }

    fn draw_into(&self, folder: &std::path::Path, name: &str) {
        let ui = self.h.opening().ui.clone_strong();
        let data = ui.global::<SwitcherData<'_>>();
        let px = |v: f32| (v * self.scale).round() as u32;
        let size = (px(data.get_width()), px(data.get_height()));
        self.screen.set_size(PhysicalSize::new(size.0, size.1));
        let mut frame = vec![PremultipliedRgbaColor::default(); (size.0 * size.1) as usize];
        for _ in 0..3 {
            self.h.advance(200);
            slint::platform::update_timers_and_animations();
            self.screen.request_redraw();
            self.screen.draw_if_needed(|renderer| {
                renderer.render(&mut frame, size.0 as usize);
            });
        }
        let previews: Vec<[u32; 4]> = if data.get_layout_mode() == 1 {
            let pad = data.get_card_slot_pad();
            let sw = data.get_card_slot_width();
            let sh = data.get_card_slot_height();
            data.get_items()
                .iter()
                .filter(|row| row.shown && row.thumb_live)
                .map(|row| [px(row.x + pad), px(row.y + pad), px(sw), px(sh)])
                .collect()
        } else {
            data.get_preview_live()
                .then(|| {
                    [
                        px(data.get_preview_x()),
                        px(data.get_preview_y()),
                        px(data.get_preview_width()),
                        px(data.get_preview_height()),
                    ]
                })
                .into_iter()
                .collect()
        };
        let rows: Vec<[u32; 4]> = data
            .get_items()
            .iter()
            .filter(|row| row.shown)
            .map(|row| {
                let h = if data.get_layout_mode() == 1 {
                    data.get_card_height()
                } else {
                    data.get_row_height()
                };
                [px(row.x), px(row.y), px(row.width), px(h)]
            })
            .collect();
        backdrop::save_into(
            folder,
            &format!("{name}-{}", self.look.name()),
            &frame,
            size,
            &previews,
            &rows,
        );
    }

    fn type_in(&self, text: &str) {
        for letter in text.chars() {
            self.h.fake.held.set(tt_core::Modifiers::ALT);
            self.h.character(&letter.to_string());
        }
    }
}

/// Each case on its own thread: a Slint platform can be set once.
fn on_a_thread(run: impl FnOnce() + Send + 'static) {
    std::thread::spawn(run).join().expect("drawn");
}

fn each_look(name: &'static str, open: Open, make: fn() -> Snapshot) {
    for look in [Look::Light, Look::Dark] {
        on_a_thread(move || Shot::new(make(), look, open, 1.0).draw(name));
    }
}

#[test]
fn the_counts_of_the_design() {
    each_look("sw-01", Open::Forward, || desktop([0, 1, 0, 0, 0, 0, 0, 0]));
    each_look("sw-03", Open::Forward, || desktop([1, 1, 1, 0, 0, 0, 0, 0]));
    each_look("sw-12", Open::Forward, twelve);
    each_look("sw-15-one-app", Open::Forward, || {
        desktop([0, 15, 0, 0, 0, 0, 0, 0])
    });
    each_look("sw-35", Open::Forward, || desktop([6, 6, 5, 4, 4, 4, 3, 3]));
    each_look("sw-60", Open::Forward, || {
        desktop([12, 10, 8, 8, 6, 6, 5, 5])
    });
}

#[test]
fn at_150_percent() {
    for look in [Look::Light, Look::Dark] {
        for (name, windows) in [
            ("sw-12-150", twelve as fn() -> Snapshot),
            ("sw-35-150", || desktop([6, 6, 5, 4, 4, 4, 3, 3])),
            ("sw-01-150", || desktop([0, 1, 0, 0, 0, 0, 0, 0])),
        ] {
            on_a_thread(move || Shot::new(windows(), look, Open::Forward, 1.5).draw(name));
        }
    }
}

#[test]
fn search_no_match_and_no_windows() {
    for look in [Look::Light, Look::Dark] {
        for (name, query) in [("sw-search", "al"), ("sw-none", "oslo")] {
            on_a_thread(move || {
                let shot = Shot::new(twelve(), look, Open::Pinned, 1.0);
                shot.type_in(query);
                shot.draw(name);
            });
        }
    }
    each_look("sw-empty", Open::Pinned, || snapshot(&[]));
}

#[test]
fn a_message_a_minimized_window_and_the_waiting_icon() {
    for look in [Look::Light, Look::Dark] {
        for (name, state) in [
            ("sw-message", None),
            ("sw-message-closed", Some(WindowState::Gone)),
        ] {
            on_a_thread(move || {
                let shot = Shot::new(twelve(), look, Open::Pinned, 1.0);
                let id = shot.h.selected().expect("a selection");
                shot.h.fake.refusing.borrow_mut().insert(id);
                match state {
                    Some(state) => {
                        shot.h.fake.states.borrow_mut().insert(id, state);
                    }
                    None => {
                        shot.h.fake.elevated.borrow_mut().insert(id);
                    }
                }
                shot.h.key(NamedKey::Enter);
                shot.draw(name);
            });
        }
        on_a_thread(move || {
            let shot = Shot::new(twelve(), look, Open::Pinned, 1.0);
            shot.type_in("downloads");
            shot.draw("sw-minimized");
        });
        on_a_thread(move || {
            let shot = Shot::new(twelve(), look, Open::Pinned, 1.0);
            shot.h.fake.no_preview.set(true);
            shot.h.key(NamedKey::Tab);
            shot.draw("sw-waiting");
        });
    }
}

/// The states of the solid design's pictures, without glass and in both contrast themes.
#[test]
fn without_glass_and_in_high_contrast() {
    for look in [
        Look::SolidLight,
        Look::SolidDark,
        Look::ContrastDark,
        Look::ContrastLight,
    ] {
        on_a_thread(move || Shot::new(twelve(), look, Open::Forward, 1.0).draw("sw-12"));
        on_a_thread(move || {
            let shot = Shot::new(desktop([6, 6, 5, 4, 4, 4, 3, 3]), look, Open::Forward, 1.0);
            shot.draw("sw-35");
        });
        on_a_thread(move || {
            let shot = Shot::new(twelve(), look, Open::Pinned, 1.0);
            shot.type_in("al");
            shot.draw("sw-search");
        });
        on_a_thread(move || {
            let shot = Shot::new(twelve(), look, Open::Pinned, 1.0);
            shot.type_in("downloads");
            shot.draw("sw-minimized");
        });
    }
}

/// Hovering a row of the shortest window: the tip stays left of the preview.
#[test]
fn the_tooltip_of_a_row() {
    use slint::LogicalPosition;

    let shot = Shot::new(twelve(), Look::Light, Open::Pinned, 1.0);
    let ui = shot.h.opening().ui.clone_strong();
    let app = ui
        .global::<SwitcherData<'_>>()
        .get_fold_apps()
        .row_data(0)
        .expect("an app row");
    shot.draw("");
    let position = LogicalPosition::new(app.x + 120.0, app.y + 16.0);
    shot.screen
        .dispatch_event(WindowEvent::PointerMoved { position });
    shot.draw("sw-tooltip");
}

fn many_apps(apps: usize, per_app: usize) -> Snapshot {
    let mut list: Vec<(isize, String, String)> = Vec::new();
    for a in 0..apps {
        let name = APPS.get(a).map_or_else(
            || format!("Studio App {:02}", a + 1),
            |(app, _)| (*app).to_owned(),
        );
        for w in 0..per_app {
            list.push((
                list.len() as isize + 1,
                name.clone(),
                format!("Document {} · {}", w + 1, name),
            ));
        }
    }
    let refs: Vec<(isize, &str, &str)> = list
        .iter()
        .map(|(id, a, t)| (*id, a.as_str(), t.as_str()))
        .collect();
    snapshot(&refs)
}

#[test]
fn render_switch_columns_matrix() {
    let Some(dir) = std::env::var_os("TT_COLUMNS_SHOTS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let _ = std::fs::create_dir_all(&dir);

    // 1. Columns: 1, 3, 12, 35, 80 windows, plus 20 apps (2 rows of columns).
    type SnapshotCase = (&'static str, fn() -> Snapshot);
    let col_counts: [SnapshotCase; 6] = [
        ("01", || desktop([0, 1, 0, 0, 0, 0, 0, 0])),
        ("03", || desktop([1, 1, 1, 0, 0, 0, 0, 0])),
        ("12", twelve),
        ("35", || desktop([6, 6, 5, 4, 4, 4, 3, 3])),
        ("80", || many_apps(10, 8)),
        ("20apps", || many_apps(20, 2)),
    ];
    for (cname, make) in col_counts {
        let looks: &[Look] = if matches!(cname, "12" | "35" | "20apps") {
            &[
                Look::Light,
                Look::Dark,
                Look::SolidLight,
                Look::SolidDark,
                Look::ContrastDark,
            ]
        } else {
            &[Look::Light, Look::Dark]
        };
        for &look in looks {
            let d = dir.clone();
            let tag = format!("columns-{cname}-100");
            on_a_thread(move || {
                Shot::new_layout(
                    crate::SwitcherLayout::Columns,
                    make(),
                    look,
                    Open::Forward,
                    1.0,
                )
                .draw_into(&d, &tag);
            });
        }
        if matches!(cname, "12" | "35") {
            for scale in [1.25f32, 1.5] {
                for look in [Look::Light, Look::Dark] {
                    let d = dir.clone();
                    let tag = format!("columns-{cname}-{}", (scale * 100.0) as u32);
                    on_a_thread(move || {
                        Shot::new_layout(
                            crate::SwitcherLayout::Columns,
                            make(),
                            look,
                            Open::Forward,
                            scale,
                        )
                        .draw_into(&d, &tag);
                    });
                }
            }
        }
    }

    // 2. Columns: selection in first, middle, and last column + search.
    for (pos_name, steps_right) in [("first", 0usize), ("middle", 2), ("last", 5)] {
        let d = dir.clone();
        let tag = format!("columns-12-sel-{pos_name}");
        on_a_thread(move || {
            let shot = Shot::new_layout(
                crate::SwitcherLayout::Columns,
                twelve(),
                Look::Dark,
                Open::Forward,
                1.0,
            );
            for _ in 0..steps_right {
                shot.h.key(NamedKey::ArrowRight);
            }
            shot.draw_into(&d, &tag);
        });
    }
    for look in [Look::Light, Look::Dark] {
        let d = dir.clone();
        on_a_thread(move || {
            let shot = Shot::new_layout(
                crate::SwitcherLayout::Columns,
                twelve(),
                look,
                Open::Pinned,
                1.0,
            );
            shot.type_in("al");
            shot.draw_into(&d, "columns-12-search");
        });
    }

    // 3. List and Compact: 3, 12, 35 windows (unfolded and folded via Left) + 7 windows in 1 app.
    for (lname, layout) in [
        ("list", crate::SwitcherLayout::List),
        ("compact", crate::SwitcherLayout::Compact),
    ] {
        let cases: [SnapshotCase; 4] = [
            ("03", || desktop([1, 1, 1, 0, 0, 0, 0, 0])),
            ("12", twelve),
            ("35", || desktop([6, 6, 5, 4, 4, 4, 3, 3])),
            ("7one", || desktop([0, 7, 0, 0, 0, 0, 0, 0])),
        ];
        for (cname, make) in cases {
            for look in [Look::Light, Look::Dark, Look::SolidDark, Look::ContrastDark] {
                let d = dir.clone();
                let tag = format!("{lname}-{cname}-unfolded");
                on_a_thread(move || {
                    Shot::new_layout(layout, make(), look, Open::Forward, 1.0).draw_into(&d, &tag);
                });
            }
            if matches!(cname, "12" | "35") {
                let d = dir.clone();
                let tag = format!("{lname}-{cname}-folded");
                on_a_thread(move || {
                    let shot = Shot::new_layout(layout, make(), Look::Dark, Open::Forward, 1.0);
                    shot.h.key(NamedKey::ArrowLeft);
                    shot.draw_into(&d, &tag);
                });
            }
        }
    }

    // 4. Mid-motion frames at 0, 40, 80, and 130 ms for a column change and a list unfolding.
    for (kind, layout, action) in [
        (
            "columns",
            crate::SwitcherLayout::Columns,
            NamedKey::ArrowRight,
        ),
        (
            "list-unfold",
            crate::SwitcherLayout::List,
            NamedKey::ArrowDown,
        ),
    ] {
        let d = dir.clone();
        on_a_thread(move || {
            let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
            let clock = Rc::new(Cell::new(Duration::ZERO));
            struct ManualClock(Rc<MinimalSoftwareWindow>, Rc<Cell<Duration>>);
            impl Platform for ManualClock {
                fn create_window_adapter(
                    &self,
                ) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
                    Ok(self.0.clone())
                }
                fn duration_since_start(&self) -> Duration {
                    self.1.get()
                }
            }
            slint::platform::set_platform(Box::new(ManualClock(screen.clone(), clock.clone())))
                .expect("manual clock thread");
            let h = Harness::on_this_platform(twelve());
            h.host.layout.set(layout);
            h.host.dark.set(true);
            h.fake.motion.set(true);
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
            // Load synthetic icons so mid-motion shots show real app icons.
            if let Some(deliver) = h.fake.deliver.borrow_mut().take() {
                let sizes = h.fake.icon_sizes.get().unwrap_or(crate::system::IconSizes {
                    row: 22,
                    caption: 40,
                    preview: 64,
                });
                let variant = |base: &Icon, side: u32| {
                    let rgba = tt_core::resample::resize_rgba(
                        &base.rgba,
                        (base.width, base.height),
                        (side, side),
                    )
                    .unwrap_or_else(|| base.rgba.clone());
                    let resized = Icon {
                        width: side,
                        height: side,
                        rgba,
                    };
                    let shadow =
                        pictures::contact_shadow(&resized.rgba, resized.width, resized.height);
                    crate::system::SizedIcon {
                        icon: resized,
                        shadow,
                    }
                };
                let identities: Vec<String> = {
                    let ws = h.fake.windows.borrow();
                    ws.as_ref()
                        .expect("windows")
                        .windows
                        .iter()
                        .map(app_identity)
                        .collect()
                };
                for identity in identities {
                    let of = APPS.iter().position(|app| {
                        identity.ends_with(&format!("{}.exe", app.0.to_lowercase()))
                    });
                    let base = icon(of.unwrap_or(0));
                    deliver(Loaded::Icon(Box::new(crate::system::IconSet {
                        identity,
                        row: variant(&base, sizes.row),
                        caption: variant(&base, sizes.caption),
                        preview: variant(&base, sizes.preview),
                    })));
                }
                h.opening().ui.global::<SwitcherData<'_>>().invoke_loaded();
            }
            // Settle initial opening fade completely at t = 500 ms.
            clock.set(Duration::from_millis(500));
            slint::platform::update_timers_and_animations();
            let ui = h.opening().ui.clone_strong();
            let data = ui.global::<SwitcherData<'_>>();
            let size = (
                data.get_width().round() as u32,
                data.get_height().round() as u32,
            );
            screen.set_size(PhysicalSize::new(size.0, size.1));
            let mut frame = vec![PremultipliedRgbaColor::default(); (size.0 * size.1) as usize];
            screen.request_redraw();
            screen.draw_if_needed(|r| {
                r.render(&mut frame, size.0 as usize);
            });
            // In List, fold first and settle so ArrowDown unfolds the next app cleanly.
            if layout == crate::SwitcherLayout::List {
                h.key(NamedKey::ArrowLeft);
                clock.set(Duration::from_millis(800));
                slint::platform::update_timers_and_animations();
                screen.request_redraw();
                screen.draw_if_needed(|r| {
                    r.render(&mut frame, size.0 as usize);
                });
            }
            let base = clock.get();
            h.key(action);
            for ms in [0u64, 40, 80, 130] {
                clock.set(base + Duration::from_millis(ms));
                slint::platform::update_timers_and_animations();
                screen.request_redraw();
                screen.draw_if_needed(|r| {
                    r.render(&mut frame, size.0 as usize);
                });
                backdrop::save_into(
                    &d,
                    &format!("motion-{kind}-{ms:03}ms-dark"),
                    &frame,
                    size,
                    &[],
                    &[],
                );
            }
        });
    }

    // 5. Thumbnails unchanged check shot.
    {
        let d = dir.clone();
        on_a_thread(move || {
            Shot::new_layout(
                crate::SwitcherLayout::Thumbnails,
                twelve(),
                Look::Dark,
                Open::Forward,
                1.0,
            )
            .draw_into(&d, "thumbnails-12-100");
        });
    }
}

/// Renders one 16 ms-stepped strip PNG per motion case into `TT_MOTION_V2_DIR` (or
/// `TT_COLUMNS_SHOTS/motion-v2`) and refreshes the 4 `motion-columns-*` shots in its parent
/// folder so every frame from 0 to 144 ms (and 208 ms for 60 ms retarget) can be inspected.
#[test]
fn render_motion_v2_strips() {
    let dir = if let Some(d) = std::env::var_os("TT_MOTION_V2_DIR") {
        std::path::PathBuf::from(d)
    } else if let Some(d) = std::env::var_os("TT_COLUMNS_SHOTS") {
        std::path::PathBuf::from(d).join("motion-v2")
    } else {
        return;
    };

    fn load_icons(h: &Harness) {
        if let Some(deliver) = h.fake.deliver.borrow_mut().take() {
            let sizes = h.fake.icon_sizes.get().unwrap_or(crate::system::IconSizes {
                row: 22,
                caption: 40,
                preview: 64,
            });
            let variant = |base: &Icon, side: u32| {
                let rgba = tt_core::resample::resize_rgba(
                    &base.rgba,
                    (base.width, base.height),
                    (side, side),
                )
                .unwrap_or_else(|| base.rgba.clone());
                let resized = Icon {
                    width: side,
                    height: side,
                    rgba,
                };
                let shadow = pictures::contact_shadow(&resized.rgba, resized.width, resized.height);
                crate::system::SizedIcon {
                    icon: resized,
                    shadow,
                }
            };
            let identities: Vec<String> = {
                let ws = h.fake.windows.borrow();
                ws.as_ref()
                    .expect("windows")
                    .windows
                    .iter()
                    .map(app_identity)
                    .collect()
            };
            for (i, identity) in identities.into_iter().enumerate() {
                let of = APPS
                    .iter()
                    .position(|app| identity.ends_with(&format!("{}.exe", app.0.to_lowercase())));
                let base = icon(of.unwrap_or(i % 8));
                deliver(Loaded::Icon(Box::new(crate::system::IconSet {
                    identity,
                    row: variant(&base, sizes.row),
                    caption: variant(&base, sizes.caption),
                    preview: variant(&base, sizes.preview),
                })));
            }
            h.opening().ui.global::<SwitcherData<'_>>().invoke_loaded();
        }
    }

    struct StripSpec {
        name: &'static str,
        layout: crate::SwitcherLayout,
        make: fn() -> Snapshot,
        setup_keys: &'static [NamedKey],
        action: NamedKey,
        retarget_at_60ms: Option<NamedKey>,
        save_single_frames_to_parent: bool,
    }

    let specs = [
        StripSpec {
            name: "columns-right",
            layout: crate::SwitcherLayout::Columns,
            make: twelve,
            setup_keys: &[],
            action: NamedKey::ArrowRight,
            retarget_at_60ms: None,
            save_single_frames_to_parent: true,
        },
        StripSpec {
            name: "columns-left",
            layout: crate::SwitcherLayout::Columns,
            make: twelve,
            setup_keys: &[NamedKey::ArrowRight, NamedKey::ArrowRight],
            action: NamedKey::ArrowLeft,
            retarget_at_60ms: None,
            save_single_frames_to_parent: false,
        },
        StripSpec {
            name: "columns-first-to-last",
            layout: crate::SwitcherLayout::Columns,
            make: twelve,
            setup_keys: &[],
            action: NamedKey::ArrowLeft,
            retarget_at_60ms: None,
            save_single_frames_to_parent: false,
        },
        StripSpec {
            name: "columns-upper-to-lower",
            layout: crate::SwitcherLayout::Columns,
            make: || many_apps(20, 2),
            setup_keys: &[],
            action: NamedKey::ArrowDown,
            retarget_at_60ms: None,
            save_single_frames_to_parent: false,
        },
        StripSpec {
            name: "columns-retarget-60ms",
            layout: crate::SwitcherLayout::Columns,
            make: twelve,
            setup_keys: &[],
            action: NamedKey::ArrowRight,
            retarget_at_60ms: Some(NamedKey::ArrowRight),
            save_single_frames_to_parent: false,
        },
        StripSpec {
            name: "list-unfold-down",
            layout: crate::SwitcherLayout::List,
            make: twelve,
            setup_keys: &[NamedKey::ArrowDown],
            action: NamedKey::ArrowDown,
            retarget_at_60ms: None,
            save_single_frames_to_parent: false,
        },
        StripSpec {
            name: "list-unfold-up",
            layout: crate::SwitcherLayout::List,
            make: twelve,
            setup_keys: &[
                NamedKey::ArrowDown,
                NamedKey::ArrowDown,
                NamedKey::ArrowDown,
                NamedKey::ArrowDown,
                NamedKey::ArrowDown,
            ],
            action: NamedKey::ArrowUp,
            retarget_at_60ms: None,
            save_single_frames_to_parent: false,
        },
        StripSpec {
            name: "compact-unfold-down",
            layout: crate::SwitcherLayout::Compact,
            make: twelve,
            setup_keys: &[NamedKey::ArrowDown],
            action: NamedKey::ArrowDown,
            retarget_at_60ms: None,
            save_single_frames_to_parent: false,
        },
        StripSpec {
            name: "compact-unfold-up",
            layout: crate::SwitcherLayout::Compact,
            make: twelve,
            setup_keys: &[
                NamedKey::ArrowDown,
                NamedKey::ArrowDown,
                NamedKey::ArrowDown,
                NamedKey::ArrowDown,
                NamedKey::ArrowDown,
            ],
            action: NamedKey::ArrowUp,
            retarget_at_60ms: None,
            save_single_frames_to_parent: false,
        },
    ];

    for spec in specs {
        let d = dir.clone();
        on_a_thread(move || {
            let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
            let clock = Rc::new(Cell::new(Duration::ZERO));
            struct ManualClock(Rc<MinimalSoftwareWindow>, Rc<Cell<Duration>>);
            impl Platform for ManualClock {
                fn create_window_adapter(
                    &self,
                ) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
                    Ok(self.0.clone())
                }
                fn duration_since_start(&self) -> Duration {
                    self.1.get()
                }
            }
            slint::platform::set_platform(Box::new(ManualClock(screen.clone(), clock.clone())))
                .expect("manual clock thread");
            let h = Harness::on_this_platform((spec.make)());
            h.host.layout.set(spec.layout);
            h.host.dark.set(true);
            h.fake.motion.set(true);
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
            load_icons(&h);

            let ui = h.opening().ui.clone_strong();
            let data = ui.global::<SwitcherData<'_>>();
            let size = (
                data.get_width().round() as u32,
                data.get_height().round() as u32,
            );
            screen.set_size(PhysicalSize::new(size.0, size.1));
            let mut frame = vec![PremultipliedRgbaColor::default(); (size.0 * size.1) as usize];

            // Settle initial opening.
            clock.set(Duration::from_millis(500));
            slint::platform::update_timers_and_animations();
            screen.request_redraw();
            screen.draw_if_needed(|r| {
                r.render(&mut frame, size.0 as usize);
            });
            for &key in spec.setup_keys {
                h.key(key);
            }
            clock.set(Duration::from_millis(800));
            slint::platform::update_timers_and_animations();
            screen.request_redraw();
            screen.draw_if_needed(|r| {
                r.render(&mut frame, size.0 as usize);
            });

            let base = clock.get();
            h.key(spec.action);
            let mut tiles: Vec<(String, Vec<PremultipliedRgbaColor>)> = Vec::new();
            let end_ms = if spec.retarget_at_60ms.is_some() {
                208
            } else {
                144
            };
            let mut retargeted = false;
            let mut ms = 0u64;
            while ms <= end_ms {
                if !retargeted
                    && ms >= 60
                    && let Some(rt_key) = spec.retarget_at_60ms
                {
                    clock.set(base + Duration::from_millis(60));
                    slint::platform::update_timers_and_animations();
                    screen.request_redraw();
                    screen.draw_if_needed(|r| {
                        r.render(&mut frame, size.0 as usize);
                    });
                    h.key(rt_key);
                    retargeted = true;
                }
                clock.set(base + Duration::from_millis(ms));
                slint::platform::update_timers_and_animations();
                screen.request_redraw();
                screen.draw_if_needed(|r| {
                    r.render(&mut frame, size.0 as usize);
                });
                let label = if spec.retarget_at_60ms.is_some() && ms == 64 {
                    "064MS (RETARGET 60MS)".to_owned()
                } else {
                    format!("{ms:03}MS")
                };
                tiles.push((label, frame.clone()));
                ms += 16;
            }
            backdrop::save_strip(&d.join(format!("{}.png", spec.name)), &tiles, size, 2);

            if spec.save_single_frames_to_parent
                && let Some(parent) = d.parent()
            {
                // Also refresh the 0, 40, 80, 130 ms columns single frames cleanly.
                let h2 = Harness::on_this_platform(twelve());
                h2.host.layout.set(crate::SwitcherLayout::Columns);
                h2.host.dark.set(true);
                h2.fake.motion.set(true);
                h2.fake.screen.set(Screen {
                    work: Rect {
                        x: 0,
                        y: 0,
                        width: 1920,
                        height: 1032,
                    },
                    scale: 1.0,
                });
                h2.press(Open::Pinned);
                h2.ready();
                h2.opening().ui.global::<Tokens<'_>>().set_glass(true);
                load_icons(&h2);
                clock.set(Duration::from_millis(1400));
                slint::platform::update_timers_and_animations();
                screen.request_redraw();
                screen.draw_if_needed(|r| {
                    r.render(&mut frame, size.0 as usize);
                });
                let b2 = clock.get();
                h2.key(NamedKey::ArrowRight);
                for sample_ms in [0u64, 40, 80, 130] {
                    clock.set(b2 + Duration::from_millis(sample_ms));
                    slint::platform::update_timers_and_animations();
                    screen.request_redraw();
                    screen.draw_if_needed(|r| {
                        r.render(&mut frame, size.0 as usize);
                    });
                    backdrop::save_into(
                        parent,
                        &format!("motion-columns-{sample_ms:03}ms-dark"),
                        &frame,
                        size,
                        &[],
                        &[],
                    );
                }
            }
        });
    }
}

#[test]
fn render_switch_layouts_matrix() {
    let Some(dir) = std::env::var_os("TT_LAYOUT_SHOTS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let layouts = [
        ("list", crate::SwitcherLayout::List),
        ("thumbnails", crate::SwitcherLayout::Thumbnails),
        ("compact", crate::SwitcherLayout::Compact),
    ];
    type SnapshotCase = (&'static str, fn() -> Snapshot);
    let counts: [SnapshotCase; 4] = [
        ("01", || desktop([0, 1, 0, 0, 0, 0, 0, 0])),
        ("03", || desktop([1, 1, 1, 0, 0, 0, 0, 0])),
        ("12", twelve),
        ("35", || desktop([6, 6, 5, 4, 4, 4, 3, 3])),
    ];
    for (lname, layout) in layouts {
        for (cname, make) in counts {
            for look in [
                Look::Light,
                Look::Dark,
                Look::SolidLight,
                Look::SolidDark,
                Look::ContrastDark,
            ] {
                let d = dir.clone();
                let tag = format!("{lname}-{cname}-100");
                on_a_thread(move || {
                    Shot::new_layout(layout, make(), look, Open::Forward, 1.0).draw_into(&d, &tag);
                });
            }
            for look in [Look::Light, Look::Dark] {
                let d = dir.clone();
                let tag = format!("{lname}-{cname}-150");
                on_a_thread(move || {
                    Shot::new_layout(layout, make(), look, Open::Forward, 1.5).draw_into(&d, &tag);
                });
            }
        }
    }
}

/// Fixture with two Google Chrome windows (same PID, 3 and 40 tabs) plus neighbouring apps.
pub(super) fn two_browser_windows_fixture() -> Snapshot {
    use std::path::PathBuf;
    use tt_core::switcher::RawWindow;

    let make = |window: isize, pid: u32, exe: &str, desc: &str, title: &str| RawWindow {
        window,
        pid,
        title: title.into(),
        visible: true,
        on_screen: true,
        monitor: 1,
        exe: Some(PathBuf::from(format!(r"C:\Program Files\{exe}"))),
        description: Some(desc.into()),
        ..RawWindow::default()
    };
    Snapshot {
        foreground: 1,
        windows: vec![
            make(
                1,
                100,
                "chrome.exe",
                "Google Chrome",
                "Project board - Google Chrome",
            ),
            make(
                2,
                100,
                "chrome.exe",
                "Google Chrome",
                "Alpine travel research - Google Chrome",
            ),
            make(
                3,
                200,
                "code.exe",
                "Visual Studio Code",
                "routes.ts · atlas - Visual Studio Code",
            ),
            make(
                4,
                200,
                "code.exe",
                "Visual Studio Code",
                "MapView.tsx · shoreline - Visual Studio Code",
            ),
            make(
                5,
                300,
                "explorer.exe",
                "File Explorer",
                "Trip photos - File Explorer",
            ),
            make(6, 400, "excel.exe", "Excel", "Travel budget.xlsx - Excel"),
            make(7, 500, "outlook.exe", "Outlook", "Inbox · Studio - Outlook"),
        ],
    }
}

pub(super) fn tabs_three() -> crate::system::ReadTabs {
    super::fake::fake_tabs(
        &[
            ("Sprint Q4 · Roadmap", false),
            ("Pull Request #418 · Review", true),
            ("CI Build Logs", false),
        ],
        false,
    )
}

pub(super) fn tabs_forty() -> crate::system::ReadTabs {
    const NAMES: [&str; 10] = [
        "Lakes of the Alps · Field Journal",
        "Rail passes for Switzerland",
        "Alpine trails · OpenStreetMap",
        "Bernina Express timetable",
        "Zermatt weather forecast",
        "Packing checklist · Notes",
        "Hotel booking · Lucerne",
        "Camera lens comparison",
        "Swiss Travel Pass FAQ",
        "Offline map export · GPX",
    ];
    let items: Vec<(String, bool)> = (0..40)
        .map(|i| {
            let title = if i < NAMES.len() {
                NAMES[i].to_owned()
            } else {
                format!("Research tab {:02} · {}", i + 1, NAMES[i % NAMES.len()])
            };
            (title, i == 1)
        })
        .collect();
    let refs: Vec<(&str, bool)> = items.iter().map(|(t, a)| (t.as_str(), *a)).collect();
    super::fake::fake_tabs(&refs, true)
}

pub(super) fn load_fixture_icons(h: &Harness) {
    if let Some(deliver) = h.fake.deliver.borrow_mut().take() {
        let sizes = h.fake.icon_sizes.get().unwrap_or(crate::system::IconSizes {
            row: 22,
            caption: 40,
            preview: 64,
        });
        let variant = |base: &Icon, side: u32| {
            let rgba =
                tt_core::resample::resize_rgba(&base.rgba, (base.width, base.height), (side, side))
                    .unwrap_or_else(|| base.rgba.clone());
            let resized = Icon {
                width: side,
                height: side,
                rgba,
            };
            let shadow = pictures::contact_shadow(&resized.rgba, resized.width, resized.height);
            crate::system::SizedIcon {
                icon: resized,
                shadow,
            }
        };
        let identities: Vec<String> = {
            let ws = h.fake.windows.borrow();
            ws.as_ref()
                .expect("windows")
                .windows
                .iter()
                .map(app_identity)
                .collect()
        };
        for (i, identity) in identities.into_iter().enumerate() {
            let base = icon(i % 8);
            deliver(Loaded::Icon(Box::new(crate::system::IconSet {
                identity,
                row: variant(&base, sizes.row),
                caption: variant(&base, sizes.caption),
                preview: variant(&base, sizes.preview),
            })));
        }
        h.opening().ui.global::<SwitcherData<'_>>().invoke_loaded();
    }
}

/// Renders screenshots and 16 ms motion strips for tabs arriving into `TT_TABS_SHOTS`.
#[test]
fn render_switch_tabs_matrix() {
    let Some(dir) = std::env::var_os("TT_TABS_SHOTS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);

    // 1. Static renders for Columns, List, Compact: two Chrome windows (3 and 40 tabs),
    //    light, dark, contrast, 100% and 150%.
    for (lname, layout) in [
        ("columns", crate::SwitcherLayout::Columns),
        ("list", crate::SwitcherLayout::List),
        ("compact", crate::SwitcherLayout::Compact),
    ] {
        for scale in [1.0f32, 1.5] {
            for look in [Look::Light, Look::Dark, Look::ContrastDark] {
                let d = dir.clone();
                let tag = format!("tabs-{lname}-{}", (scale * 100.0) as u32);
                on_a_thread(move || {
                    let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
                    let clock = Rc::new(Cell::new(Duration::ZERO));
                    struct ManualClock(Rc<MinimalSoftwareWindow>, Rc<Cell<Duration>>);
                    impl Platform for ManualClock {
                        fn create_window_adapter(
                            &self,
                        ) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError>
                        {
                            Ok(self.0.clone())
                        }
                        fn duration_since_start(&self) -> Duration {
                            self.1.get()
                        }
                    }
                    slint::platform::set_platform(Box::new(ManualClock(
                        screen.clone(),
                        clock.clone(),
                    )))
                    .expect("manual clock thread");

                    let h = Harness::on_this_platform(two_browser_windows_fixture());
                    h.host.layout.set(layout);
                    h.host
                        .dark
                        .set(matches!(look, Look::Dark | Look::SolidDark));
                    h.host.contrast.set(look == Look::ContrastDark);
                    h.fake.motion.set(false);
                    let (work_w, work_h) = if scale >= 1.5 {
                        (2560, 1368)
                    } else {
                        (1920, 1032)
                    };
                    h.fake.screen.set(Screen {
                        work: Rect {
                            x: 0,
                            y: 0,
                            width: work_w,
                            height: work_h,
                        },
                        scale,
                    });
                    screen.dispatch_event(WindowEvent::ScaleFactorChanged {
                        scale_factor: scale,
                    });
                    h.press(Open::Pinned);
                    h.ready();
                    let glass = matches!(look, Look::Light | Look::Dark);
                    h.opening().ui.global::<Tokens<'_>>().set_glass(glass);
                    load_fixture_icons(&h);

                    // Advance past 80 ms dwell -> deliver 40+ tabs (window 2) then 3 tabs (window 1).
                    clock.set(Duration::from_millis(120));
                    slint::platform::update_timers_and_animations();
                    assert!(h.deliver_tabs(2, tabs_forty()), "{tag}: deliver win 2");
                    assert!(h.deliver_tabs(1, tabs_three()), "{tag}: deliver win 1");
                    // Step Right into window 2's active tab so tab selection styling is visible.
                    h.key(NamedKey::ArrowRight);
                    clock.set(Duration::from_millis(400));
                    slint::platform::update_timers_and_animations();

                    let ui = h.opening().ui.clone_strong();
                    let data = ui.global::<SwitcherData<'_>>();
                    let size = (
                        (data.get_width() * scale).round() as u32,
                        (data.get_height() * scale).round() as u32,
                    );
                    screen.set_size(PhysicalSize::new(size.0, size.1));
                    let mut frame =
                        vec![PremultipliedRgbaColor::default(); (size.0 * size.1) as usize];
                    screen.request_redraw();
                    screen.draw_if_needed(|r| {
                        r.render(&mut frame, size.0 as usize);
                    });
                    let suffix = match look {
                        Look::Light => "light",
                        Look::Dark => "dark",
                        Look::ContrastDark => "contrast-dark",
                        Look::ContrastLight => "contrast-light",
                        Look::SolidLight => "solid-light",
                        Look::SolidDark => "solid-dark",
                    };
                    backdrop::save_into(&d, &format!("{tag}-{suffix}"), &frame, size, &[], &[]);
                });
            }
        }
    }

    // 2. Motion strips (every 16 ms from 0 to 144 ms) for tabs arriving in Columns, List, Compact.
    for (lname, layout) in [
        ("columns", crate::SwitcherLayout::Columns),
        ("list", crate::SwitcherLayout::List),
        ("compact", crate::SwitcherLayout::Compact),
    ] {
        let d = dir.clone();
        on_a_thread(move || {
            let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
            let clock = Rc::new(Cell::new(Duration::ZERO));
            struct ManualClock(Rc<MinimalSoftwareWindow>, Rc<Cell<Duration>>);
            impl Platform for ManualClock {
                fn create_window_adapter(
                    &self,
                ) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
                    Ok(self.0.clone())
                }
                fn duration_since_start(&self) -> Duration {
                    self.1.get()
                }
            }
            slint::platform::set_platform(Box::new(ManualClock(screen.clone(), clock.clone())))
                .expect("manual clock thread");

            let h = Harness::on_this_platform(two_browser_windows_fixture());
            h.host.layout.set(layout);
            h.host.dark.set(true);
            h.fake.motion.set(true);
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

            let ui = h.opening().ui.clone_strong();
            let data = ui.global::<SwitcherData<'_>>();
            let size = (
                data.get_width().round() as u32,
                data.get_height().round() as u32,
            );
            screen.set_size(PhysicalSize::new(size.0, size.1));
            let mut frame = vec![PremultipliedRgbaColor::default(); (size.0 * size.1) as usize];

            // Select window 1 (top Chrome window) so arriving tabs push window 2 downward smoothly!
            h.key(NamedKey::ArrowUp);
            clock.set(Duration::from_millis(500));
            slint::platform::update_timers_and_animations();
            screen.request_redraw();
            screen.draw_if_needed(|r| {
                r.render(&mut frame, size.0 as usize);
            });
            // Dwell timer fires -> window 1 read starts.
            clock.set(Duration::from_millis(600));
            slint::platform::update_timers_and_animations();

            let base = clock.get();
            h.deliver_tabs(1, tabs_three());
            let mut tiles: Vec<(String, Vec<PremultipliedRgbaColor>)> = Vec::new();
            let mut ms = 0u64;
            while ms <= 144 {
                clock.set(base + Duration::from_millis(ms));
                slint::platform::update_timers_and_animations();
                screen.request_redraw();
                screen.draw_if_needed(|r| {
                    r.render(&mut frame, size.0 as usize);
                });
                tiles.push((format!("{ms:03}MS"), frame.clone()));
                ms += 16;
            }
            backdrop::save_strip(&d.join(format!("motion-tabs-{lname}.png")), &tiles, size, 2);
        });
    }
}

/// Fixture with a single Google Chrome window (40 tabs) plus neighbouring apps.
fn one_browser_window_fixture() -> Snapshot {
    use std::path::PathBuf;
    use tt_core::switcher::RawWindow;

    let make = |window: isize, pid: u32, exe: &str, desc: &str, title: &str| RawWindow {
        window,
        pid,
        title: title.into(),
        visible: true,
        on_screen: true,
        monitor: 1,
        exe: Some(PathBuf::from(format!(r"C:\Program Files\{exe}"))),
        description: Some(desc.into()),
        ..RawWindow::default()
    };
    Snapshot {
        foreground: 3,
        windows: vec![
            make(
                3,
                200,
                "code.exe",
                "Visual Studio Code",
                "routes.ts · atlas - Visual Studio Code",
            ),
            make(
                2,
                100,
                "chrome.exe",
                "Google Chrome",
                "Alpine travel research - Google Chrome",
            ),
            make(
                4,
                200,
                "code.exe",
                "Visual Studio Code",
                "MapView.tsx · shoreline - Visual Studio Code",
            ),
            make(
                5,
                300,
                "explorer.exe",
                "File Explorer",
                "Trip photos - File Explorer",
            ),
            make(6, 400, "excel.exe", "Excel", "Travel budget.xlsx - Excel"),
            make(7, 500, "outlook.exe", "Outlook", "Inbox · Studio - Outlook"),
        ],
    }
}

/// Follow-up renders: Columns with 1 and 2 browser windows at 100 and 150 %
/// in light, plus one 16 ms Columns motion strip (`TT_TABS_FOLLOWUP_SHOTS`).
#[test]
fn render_switch_tabs_followup() {
    let Some(dir) = std::env::var_os("TT_TABS_FOLLOWUP_SHOTS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);

    struct ManualClock(Rc<MinimalSoftwareWindow>, Rc<Cell<Duration>>);
    impl Platform for ManualClock {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(self.0.clone())
        }
        fn duration_since_start(&self) -> Duration {
            self.1.get()
        }
    }

    type Fixture = (&'static str, fn() -> Snapshot, bool);
    let cases: [Fixture; 2] = [
        ("1win", one_browser_window_fixture, false),
        ("2win", two_browser_windows_fixture, true),
    ];

    for (cname, make_snap, has_win1) in cases {
        for scale in [1.0f32, 1.5] {
            let d = dir.clone();
            let tag = format!("tabs-columns-{cname}-{}-light", (scale * 100.0) as u32);
            on_a_thread(move || {
                let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
                let clock = Rc::new(Cell::new(Duration::ZERO));
                slint::platform::set_platform(Box::new(ManualClock(screen.clone(), clock.clone())))
                    .expect("manual clock thread");

                let h = Harness::on_this_platform(make_snap());
                h.host.layout.set(crate::SwitcherLayout::Columns);
                h.host.dark.set(false);
                h.host.contrast.set(false);
                h.fake.motion.set(false);
                h.fake.screen.set(Screen {
                    work: Rect {
                        x: 0,
                        y: 0,
                        width: 1920,
                        height: 1032,
                    },
                    scale,
                });
                screen.dispatch_event(WindowEvent::ScaleFactorChanged {
                    scale_factor: scale,
                });
                h.press(Open::Pinned);
                h.ready();
                h.opening().ui.global::<Tokens<'_>>().set_glass(true);
                load_fixture_icons(&h);

                clock.set(Duration::from_millis(120));
                slint::platform::update_timers_and_animations();
                assert!(h.deliver_tabs(2, tabs_forty()), "{tag}: deliver win 2");
                if has_win1 {
                    assert!(h.deliver_tabs(1, tabs_three()), "{tag}: deliver win 1");
                }
                h.key(NamedKey::ArrowRight);
                clock.set(Duration::from_millis(400));
                slint::platform::update_timers_and_animations();

                let ui = h.opening().ui.clone_strong();
                let data = ui.global::<SwitcherData<'_>>();
                let size = (
                    (data.get_width() * scale).round() as u32,
                    (data.get_height() * scale).round() as u32,
                );
                screen.set_size(PhysicalSize::new(size.0, size.1));
                let mut frame = vec![PremultipliedRgbaColor::default(); (size.0 * size.1) as usize];
                screen.request_redraw();
                screen.draw_if_needed(|r| {
                    r.render(&mut frame, size.0 as usize);
                });
                backdrop::save_into(&d, &tag, &frame, size, &[], &[]);
            });
        }
    }

    // One 16 ms Columns motion strip (tabs arriving on window 1, pushing window 2 smoothly).
    let d = dir.clone();
    on_a_thread(move || {
        let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        let clock = Rc::new(Cell::new(Duration::ZERO));
        slint::platform::set_platform(Box::new(ManualClock(screen.clone(), clock.clone())))
            .expect("manual clock thread");

        let h = Harness::on_this_platform(two_browser_windows_fixture());
        h.host.layout.set(crate::SwitcherLayout::Columns);
        h.host.dark.set(true);
        h.fake.motion.set(true);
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

        let ui = h.opening().ui.clone_strong();
        let data = ui.global::<SwitcherData<'_>>();
        let size = (
            data.get_width().round() as u32,
            data.get_height().round() as u32,
        );
        screen.set_size(PhysicalSize::new(size.0, size.1));
        let mut frame = vec![PremultipliedRgbaColor::default(); (size.0 * size.1) as usize];

        h.key(NamedKey::ArrowUp);
        clock.set(Duration::from_millis(500));
        slint::platform::update_timers_and_animations();
        screen.request_redraw();
        screen.draw_if_needed(|r| {
            r.render(&mut frame, size.0 as usize);
        });
        clock.set(Duration::from_millis(600));
        slint::platform::update_timers_and_animations();

        let base = clock.get();
        h.deliver_tabs(1, tabs_three());
        let mut tiles: Vec<(String, Vec<PremultipliedRgbaColor>)> = Vec::new();
        let mut ms = 0u64;
        while ms <= 144 {
            clock.set(base + Duration::from_millis(ms));
            slint::platform::update_timers_and_animations();
            screen.request_redraw();
            screen.draw_if_needed(|r| {
                r.render(&mut frame, size.0 as usize);
            });
            tiles.push((format!("{ms:03}MS"), frame.clone()));
            ms += 16;
        }
        backdrop::save_strip(&d.join("motion-tabs-columns-v2.png"), &tiles, size, 2);
    });
}

/// Zoom renders (`TT_ZOOM_SHOTS`): Columns light at 100 and 150 % with fake pictures drawn
/// in every column, plus three 16 ms motion strips (right neighbour, first to last, retarget at
/// 60 ms) with fake pictures zooming/fading in lockstep with their columns.
#[test]
fn render_switch_zoom_shots() {
    let Some(dir) = std::env::var_os("TT_ZOOM_SHOTS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);

    struct ManualClock(Rc<MinimalSoftwareWindow>, Rc<Cell<Duration>>);
    impl Platform for ManualClock {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(self.0.clone())
        }
        fn duration_since_start(&self) -> Duration {
            self.1.get()
        }
    }

    let collect_previews = |h: &Harness, scale: f32| -> Vec<backdrop::FakePreview> {
        let mut snaps = h.opening().preview.borrow().column_snapshots();
        snaps.sort_by_key(|&(app, _, _, _)| app);
        snaps
            .into_iter()
            .map(|(app, _win, area, opacity)| backdrop::FakePreview {
                rect: [
                    (area.x * scale).round().max(0.0) as u32,
                    (area.y * scale).round().max(0.0) as u32,
                    (area.width * scale).round().max(1.0) as u32,
                    (area.height * scale).round().max(1.0) as u32,
                ],
                opacity,
                hue: app,
            })
            .collect()
    };

    // 1. Static Columns light renders at 100 % and 150 % with fake pictures drawn.
    for scale in [1.0f32, 1.5] {
        let d = dir.clone();
        let tag = format!("columns-zoom-{}-light", (scale * 100.0) as u32);
        on_a_thread(move || {
            let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
            let clock = Rc::new(Cell::new(Duration::ZERO));
            slint::platform::set_platform(Box::new(ManualClock(screen.clone(), clock.clone())))
                .expect("manual clock thread");

            let h = Harness::on_this_platform(two_browser_windows_fixture());
            let epoch = h.fake.now.get();
            h.host.layout.set(crate::SwitcherLayout::Columns);
            h.host.dark.set(false);
            h.host.contrast.set(false);
            h.fake.motion.set(false);
            h.fake.screen.set(Screen {
                work: Rect {
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1032,
                },
                scale,
            });
            screen.dispatch_event(WindowEvent::ScaleFactorChanged {
                scale_factor: scale,
            });
            h.press(Open::Pinned);
            h.ready();
            h.opening().ui.global::<Tokens<'_>>().set_glass(true);
            load_fixture_icons(&h);

            let advance_to = |at: Duration| {
                clock.set(at);
                h.fake.now.set(epoch + at);
                slint::platform::update_timers_and_animations();
            };
            advance_to(Duration::from_millis(120));
            assert!(h.deliver_tabs(2, tabs_forty()), "{tag}: win 2 tabs");
            assert!(h.deliver_tabs(1, tabs_three()), "{tag}: win 1 tabs");
            advance_to(Duration::from_millis(400));

            let ui = h.opening().ui.clone_strong();
            let data = ui.global::<SwitcherData<'_>>();
            let size = (
                (data.get_width() * scale).round() as u32,
                (data.get_height() * scale).round() as u32,
            );
            screen.set_size(PhysicalSize::new(size.0, size.1));
            let mut frame = vec![PremultipliedRgbaColor::default(); (size.0 * size.1) as usize];
            screen.request_redraw();
            screen.draw_if_needed(|r| {
                r.render(&mut frame, size.0 as usize);
            });
            let previews = collect_previews(&h, scale);
            backdrop::save_into_with_previews(&d, &tag, &frame, size, &previews);
        });
    }

    // 2. Three 16 ms motion strips with fake pictures drawn: right neighbour, first to last,
    //    and retarget at 60 ms.
    struct ZoomStripCase {
        filename: &'static str,
        first_key: NamedKey,
        retarget: Option<(u64, NamedKey)>,
        end_ms: u64,
    }
    let strip_cases = [
        ZoomStripCase {
            filename: "motion-zoom-right-neighbour.png",
            first_key: NamedKey::ArrowRight,
            retarget: None,
            end_ms: 240,
        },
        ZoomStripCase {
            filename: "motion-zoom-first-to-last.png",
            first_key: NamedKey::ArrowLeft,
            retarget: None,
            end_ms: 256,
        },
        ZoomStripCase {
            filename: "motion-zoom-retarget-60ms.png",
            first_key: NamedKey::ArrowRight,
            retarget: Some((60, NamedKey::ArrowRight)),
            end_ms: 304,
        },
    ];

    for case in strip_cases {
        let ZoomStripCase {
            filename,
            first_key,
            retarget,
            end_ms,
        } = case;
        let d = dir.clone();
        let filename = filename.to_owned();
        on_a_thread(move || {
            let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
            let clock = Rc::new(Cell::new(Duration::ZERO));
            slint::platform::set_platform(Box::new(ManualClock(screen.clone(), clock.clone())))
                .expect("manual clock thread");

            let h = Harness::on_this_platform(two_browser_windows_fixture());
            let epoch = h.fake.now.get();
            h.host.layout.set(crate::SwitcherLayout::Columns);
            h.host.dark.set(false);
            h.host.contrast.set(false);
            h.fake.motion.set(true);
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

            let advance_to = |at: Duration| {
                clock.set(at);
                h.fake.now.set(epoch + at);
                slint::platform::update_timers_and_animations();
            };

            let ui = h.opening().ui.clone_strong();
            let data = ui.global::<SwitcherData<'_>>();
            let size = (
                data.get_width().round() as u32,
                data.get_height().round() as u32,
            );
            screen.set_size(PhysicalSize::new(size.0, size.1));
            let mut frame = vec![PremultipliedRgbaColor::default(); (size.0 * size.1) as usize];

            // Settle initial opening + opening fade so all 5 column thumbnails are live.
            advance_to(Duration::from_millis(500));
            screen.request_redraw();
            screen.draw_if_needed(|r| {
                r.render(&mut frame, size.0 as usize);
            });

            let base = clock.get();
            h.key(first_key);
            let mut did_retarget = false;
            let mut tiles: Vec<(
                String,
                Vec<PremultipliedRgbaColor>,
                Vec<backdrop::FakePreview>,
            )> = Vec::new();
            let mut ms = 0u64;
            while ms <= end_ms {
                if !did_retarget
                    && let Some((rt_ms, rt_key)) = retarget
                    && ms >= rt_ms
                {
                    advance_to(base + Duration::from_millis(rt_ms));
                    h.key(rt_key);
                    did_retarget = true;
                }
                advance_to(base + Duration::from_millis(ms));
                screen.request_redraw();
                screen.draw_if_needed(|r| {
                    r.render(&mut frame, size.0 as usize);
                });
                let label = if let Some((rt_ms, _)) = retarget
                    && ms == rt_ms + 4
                {
                    format!("{ms:03}MS (RT)")
                } else {
                    format!("{ms:03}MS")
                };
                tiles.push((label, frame.clone(), collect_previews(&h, 1.0)));
                ms += 16;
            }
            backdrop::save_strip_with_previews(&d.join(filename), &tiles, size, 2, true);
        });
    }
}

#[test]
fn settings_button_header_all_layouts() {
    use i_slint_backend_testing::ElementQuery;
    use tt_core::settings::SwitcherLayout;

    let layouts = [
        ("list", SwitcherLayout::List),
        ("compact", SwitcherLayout::Compact),
        ("thumbnails", SwitcherLayout::Thumbnails),
        ("columns", SwitcherLayout::Columns),
    ];

    for (lname, layout) in layouts {
        for (size_tag, work_w, make) in [
            (
                "small",
                520,
                (|| desktop([0, 1, 0, 0, 0, 0, 0, 0])) as fn() -> Snapshot,
            ),
            ("usual", 1920, twelve as fn() -> Snapshot),
        ] {
            for (look, scale) in [
                (Look::Light, 1.0_f32),
                (Look::Dark, 1.0),
                (Look::Light, 1.25),
                (Look::Dark, 1.25),
            ] {
                on_a_thread(move || {
                    let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
                    slint::platform::set_platform(Box::new(Headless(
                        screen.clone(),
                        Cell::default(),
                    )))
                    .expect("a new thread");
                    let h = Harness::on_this_platform(make());
                    h.host.layout.set(layout);
                    h.host.dark.set(look == Look::Dark);
                    h.fake.motion.set(false);
                    h.fake.screen.set(Screen {
                        work: Rect {
                            x: 0,
                            y: 0,
                            width: (work_w as f32 * scale) as i32,
                            height: (900.0 * scale) as i32,
                        },
                        scale,
                    });
                    screen.dispatch_event(WindowEvent::ScaleFactorChanged {
                        scale_factor: scale,
                    });
                    h.press(Open::Pinned);
                    h.ready();
                    h.opening().ui.global::<Tokens<'_>>().set_glass(true);
                    let shot = Shot {
                        screen,
                        h,
                        look,
                        scale,
                    };
                    shot.load_icons();
                    let percent = (scale * 100.0) as u32;
                    shot.draw(&format!("sw-settings-{lname}-{size_tag}-{percent}"));

                    let ui = shot.h.opening().ui.clone_strong();
                    let width = ui.global::<SwitcherData<'_>>().get_width();
                    let find = |id: &str| {
                        let wanted = id.to_owned();
                        ElementQuery::from_root(&ui)
                            .match_predicate(move |e| e.accessible_id().as_deref() == Some(&wanted))
                            .find_first()
                    };
                    let gear = find("sw-open-settings").expect("settings button");
                    let search = find("sw-search").expect("search field");
                    assert_eq!(
                        gear.accessible_label().as_deref(),
                        Some("Quick Switch settings")
                    );
                    assert!(gear.size().width >= 32.0 && gear.size().height >= 32.0);
                    assert!(
                        gear.absolute_position().x + gear.size().width <= width,
                        "{lname}-{size_tag}: gear clipped past right edge"
                    );
                    assert!(
                        search.absolute_position().x + search.size().width
                            < gear.absolute_position().x,
                        "{lname}-{size_tag}: search overlaps gear"
                    );
                    if let Some(hint) = find("sw-hint")
                        && hint.size().width > 0.0
                    {
                        assert!(
                            search.absolute_position().x + search.size().width
                                <= hint.absolute_position().x,
                            "{lname}-{size_tag}: search overlaps hint"
                        );
                        assert!(
                            hint.absolute_position().x + hint.size().width
                                <= gear.absolute_position().x,
                            "{lname}-{size_tag}: hint overlaps gear"
                        );
                    }
                });
            }
        }
    }
}
