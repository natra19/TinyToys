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
        let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(screen.clone(), Cell::default())))
            .expect("a new thread");
        let h = Harness::on_this_platform(windows);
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
    let row = ui
        .global::<SwitcherData<'_>>()
        .get_items()
        .row_data(1)
        .expect("a row");
    shot.draw("");
    let position = LogicalPosition::new(row.x + 120.0, row.y + 16.0);
    shot.screen
        .dispatch_event(WindowEvent::PointerMoved { position });
    shot.draw("sw-tooltip");
}
