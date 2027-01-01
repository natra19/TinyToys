//! The states of the design through the real software renderer, into a buffer instead of a
//! screen. `TT_SHOTS=<folder>` also writes them as PNG files; glass is laid over a plain
//! stand-in for the backdrop. The names are invented.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use i_slint_backend_testing::mock_elapsed_time;
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{Key, Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, PhysicalSize};
use tt_win::shell_items::{App, IconImage, ShellTarget};

use super::fake::Setup;
use super::fixtures::window;
use crate::desktop::Signal;
use crate::ui::Tokens;

struct Headless(Rc<MinimalSoftwareWindow>, Cell<Duration>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }

    // time passes between frames, so that the rise and colour fades are over in the picture
    fn duration_since_start(&self) -> Duration {
        let next = self.1.get() + Duration::from_millis(100);
        self.1.set(next);
        next
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Light,
    Dark,
    SolidLight,
    SolidDark,
    Contrast,
}

impl Look {
    fn name(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::SolidLight => "light-solid",
            Self::SolidDark => "dark-solid",
            Self::Contrast => "contrast",
        }
    }
}

const NAMES: [&str; 23] = [
    "Surfer",
    "Mailroom",
    "Ledger",
    "Jotter",
    "Draftpad",
    "Slides Studio",
    "Abacus",
    "Bazaar",
    "Settings",
    "Files",
    "Thunder Control Center",
    "Keyboard Helper",
    "Power Tools (Preview)",
    "Toolbox",
    "Tunnel Client",
    "Notebook",
    "Soundwave",
    "Huddle (Web)",
    "Reel Player",
    "Code Forge",
    "Branch Desk",
    "Containers",
    "Requester",
];

/// Names for a long list of installed apps.
fn installed() -> Vec<String> {
    let mut all: Vec<String> = NAMES.iter().map(|n| (*n).to_owned()).collect();
    for letter in 'A'..='Z' {
        for tail in ["lmanac", "urora Editor", "tlas Viewer", "nchor"] {
            all.push(format!("{letter}{tail}"));
        }
    }
    all.push("7 Zipper".into());
    all
}

fn name(i: usize) -> String {
    installed().swap_remove(i)
}

fn item(i: usize) -> String {
    let name = name(i);
    format!("[[group.item]]\ntype = \"app\"\napp_id = \"{name}\"\nname = \"{name}\"\n")
}

/// `loose` pins and folders of `(name, colour, members, position)`.
fn layout(loose: usize, folders: &[(&str, &str, usize, usize)]) -> String {
    let mut text = "version = 1\n[[group]]\nname = \"Pinned\"\n".to_owned();
    let mut next = 0;
    for _ in 0..loose {
        text += &item(next);
        next += 1;
    }
    for (group, color, members, at) in folders {
        text += &format!("[[group]]\nname = \"{group}\"\ncolor = \"{color}\"\nat = {at}\n");
        for _ in 0..*members {
            text += &item(next);
            next += 1;
        }
    }
    text
}

fn three() -> String {
    layout(
        20,
        &[
            ("Development", "lilac", 4, 0),
            ("Office", "neutral", 3, 1),
            ("Media", "rose", 2, 2),
        ],
    )
}

/// A rounded square with a white dot, in a colour of its own.
fn picture(seed: usize) -> IconImage {
    const COLORS: [[u8; 3]; 7] = [
        [43, 122, 204],
        [139, 92, 196],
        [47, 133, 90],
        [20, 138, 152],
        [196, 77, 136],
        [200, 105, 20],
        [209, 75, 70],
    ];
    let size = 72_i32;
    let color = COLORS[seed % COLORS.len()];
    let mut rgba = Vec::new();
    for y in 0..size {
        for x in 0..size {
            let corner = |v: i32| (16 - v).max(v - (size - 17)).max(0);
            let inside = corner(x).pow(2) + corner(y).pow(2) <= 196;
            let dot = (x - 36).pow(2) + (y - 36).pow(2) <= 144;
            let pixel = if dot { [255, 255, 255] } else { color };
            rgba.extend_from_slice(&pixel);
            rgba.push(if inside { 255 } else { 0 });
        }
    }
    IconImage {
        width: size as u32,
        height: size as u32,
        rgba,
    }
}

struct Screen {
    screen: Rc<MinimalSoftwareWindow>,
    setup: Setup,
    look: Look,
    scale: f32,
}

impl Screen {
    fn open(layout: &str, look: Look, scale: f32, prepare: impl FnOnce(&Setup)) -> Self {
        let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(screen.clone(), Cell::default())))
            .expect("a new thread");
        let setup = Setup::closed(Some(layout));
        setup
            .host
            .dark
            .set(matches!(look, Look::Dark | Look::SolidDark));
        setup.host.contrast.set(look == Look::Contrast);
        let mut monitor = setup.desktop.screen.get();
        monitor.scale = scale;
        monitor.work = (0, 0, 3840, 2100);
        monitor.bounds = (0, 0, 3840, 2160);
        setup.desktop.screen.set(monitor);
        {
            let mut disk = setup.desktop.shell.0.lock().expect("fake");
            let names = installed();
            for (i, app) in names.iter().enumerate() {
                disk.icons.insert(ShellTarget::App(app.clone()), picture(i));
            }
            disk.apps = Some(
                names
                    .into_iter()
                    .map(|name| App {
                        app_id: name.clone(),
                        name,
                        exe: None,
                    })
                    .collect(),
            );
            disk.windows = ["Mailroom", "Files", "Surfer"]
                .iter()
                .enumerate()
                .map(|(i, app)| window(i as isize + 1, app, app, false))
                .collect();
        }
        prepare(&setup);
        let this = Self {
            screen,
            setup,
            look,
            scale,
        };
        this.setup.popup.toggle(Instant::now());
        this.run();
        let signal = this.setup.desktop.signal.borrow().clone().expect("shown");
        signal(Signal::Focused(7));
        this.run();
        this
    }

    /// Runs the workers and what they post, then lets timers run.
    fn run(&self) {
        for _ in 0..600 {
            let job = self.setup.desktop.jobs.borrow_mut().pop_front();
            let posted = self.setup.desktop.posted.lock().expect("fake").pop_front();
            let idle = job.is_none() && posted.is_none();
            if let Some(job) = job {
                job();
            }
            if let Some(job) = posted {
                job();
            }
            slint::platform::update_timers_and_animations();
            if idle {
                break;
            }
        }
    }

    fn send(&self, event: WindowEvent) {
        self.screen.dispatch_event(event);
        self.run();
    }

    fn key(&self, key: impl Into<slint::SharedString>) {
        let text = key.into();
        self.send(WindowEvent::KeyPressed { text: text.clone() });
        self.send(WindowEvent::KeyReleased { text });
    }

    fn click(&self, id: &str) {
        self.setup.element(id).invoke_accessible_default_action();
        self.run();
    }

    /// Right click, then Rename, with the caret put at the end.
    fn click_rename(&self, id: &str) {
        let at = self.middle(id, 0.5);
        self.send(WindowEvent::PointerMoved { position: at });
        for event in [
            WindowEvent::PointerPressed {
                position: at,
                button: PointerEventButton::Right,
            },
            WindowEvent::PointerReleased {
                position: at,
                button: PointerEventButton::Right,
            },
        ] {
            self.send(event);
        }
        self.click("qa-menu-rename");
        self.key(Key::End);
    }

    fn middle(&self, id: &str, along: f32) -> LogicalPosition {
        let element = self.setup.element(id);
        let (at, size) = (element.absolute_position(), element.size());
        LogicalPosition::new(at.x + size.width * along, at.y + size.height / 2.0)
    }

    fn hold(&self, from: LogicalPosition, to: LogicalPosition) {
        self.send(WindowEvent::PointerMoved { position: from });
        self.send(WindowEvent::PointerPressed {
            position: from,
            button: PointerEventButton::Left,
        });
        for step in 1..=8 {
            let part = step as f32 / 8.0;
            let position = LogicalPosition::new(
                from.x + (to.x - from.x) * part,
                from.y + (to.y - from.y) * part,
            );
            self.send(WindowEvent::PointerMoved { position });
        }
    }

    fn release(&self, position: LogicalPosition) {
        self.send(WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        });
    }

    fn draw(&self, name: &str) {
        let glass = matches!(self.look, Look::Light | Look::Dark);
        self.setup.ui().global::<Tokens<'_>>().set_glass(glass);
        self.screen.dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: self.scale,
        });
        let (width, height) = self.setup.qa(|qa| (qa.get_width(), qa.get_height()));
        let width = (width * self.scale).round() as u32;
        let height = (height * self.scale).round() as u32;
        self.screen.set_size(PhysicalSize::new(width, height));
        let mut frame = vec![PremultipliedRgbaColor::default(); (width * height) as usize];
        // change handlers, layout and animations settle over a few turns
        for _ in 0..30 {
            mock_elapsed_time(Duration::from_millis(20));
            slint::platform::update_timers_and_animations();
            self.screen.request_redraw();
            self.screen.draw_if_needed(|renderer| {
                renderer.render(&mut frame, width as usize);
            });
        }
        let first = frame[0];
        assert!(
            frame
                .iter()
                .any(|p| (p.red, p.alpha) != (first.red, first.alpha)),
            "{name}: a flat picture"
        );
        let Some(folder) = std::env::var_os("TT_SHOTS") else {
            return;
        };
        let back: [u8; 3] = match self.look {
            Look::Light => [214, 222, 238],
            _ => [34, 30, 48],
        };
        let bytes: Vec<u8> = frame
            .iter()
            .flat_map(|p| {
                let under = |c: u8, b: u8| {
                    let rest = u32::from(b) * u32::from(255 - p.alpha) / 255;
                    (u32::from(c) + rest).min(255) as u8
                };
                [
                    under(p.red, back[0]),
                    under(p.green, back[1]),
                    under(p.blue, back[2]),
                ]
            })
            .collect();
        let scale = (self.scale * 100.0) as u32;
        let look = self.look.name();
        let folder = std::path::PathBuf::from(folder);
        std::fs::create_dir_all(&folder).expect("the shots folder");
        let file = std::fs::File::create(folder.join(format!("{name}-{look}-{scale}.png")));
        let out = std::io::BufWriter::new(file.expect("a shot file"));
        let mut encoder = png::Encoder::new(out, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("header");
        writer.write_image_data(&bytes).expect("pixels");
    }
}

/// Each look on a thread of its own: a thread takes one platform.
fn each(looks: &[(Look, f32)], run: impl Fn(Look, f32) + Sync) {
    std::thread::scope(|scope| {
        for &(look, scale) in looks {
            let run = &run;
            scope.spawn(move || run(look, scale));
        }
    });
}

const ALL_LOOKS: [(Look, f32); 6] = [
    (Look::Dark, 1.0),
    (Look::Light, 1.0),
    (Look::SolidDark, 1.0),
    (Look::SolidLight, 1.0),
    (Look::Contrast, 1.0),
    (Look::Dark, 1.5),
];

const MAIN_LOOKS: [(Look, f32); 3] = [(Look::Dark, 1.0), (Look::Light, 1.0), (Look::Contrast, 1.0)];

#[test]
fn boards_of_6_23_and_80_pins() {
    let looks = [ALL_LOOKS.as_slice(), &[(Look::Light, 1.5)]].concat();
    each(&looks, |look, scale| {
        std::thread::scope(|scope| {
            scope.spawn(move || Screen::open(&layout(6, &[]), look, scale, |_| {}).draw("start-6"));
            scope.spawn(move || {
                Screen::open(&layout(23, &[]), look, scale, |_| {}).draw("start-23");
            });
            scope.spawn(move || {
                Screen::open(&layout(80, &[]), look, scale, |_| {}).draw("large-80");
            });
        });
        Screen::open(&three(), look, scale, |_| {}).draw("three");
    });
}

#[test]
fn views_and_search() {
    each(&ALL_LOOKS, |look, scale| {
        let screen = Screen::open(&three(), look, scale, |setup| {
            let history = "version = 1\n[[entry]]\napp_id = \"Notebook\"\nlaunched_at = 1000\n";
            let file = setup.folder.path().join("quick-access-recent.toml");
            std::fs::write(file, history).expect("written");
        });
        screen.click("qa-view-all");
        screen.draw("all");
        screen.click("qa-view-recent");
        screen.draw("recent");
        screen.click("qa-recent-toggle");
        screen.draw("recent-ask-off");
        screen.click("qa-card-primary");
        screen.draw("recent-off");
        screen.click("qa-view-pinned");
        for typed in ["o", "r"] {
            screen.key(typed);
        }
        screen.draw("search");
    });
}

#[test]
fn folders_open_and_their_menus() {
    for members in [4, 12, 20] {
        each(&MAIN_LOOKS, |look, scale| {
            let layout = layout(10, &[("Development", "lilac", members, 0)]);
            let screen = Screen::open(&layout, look, scale, |_| {});
            screen.click("qa-group-1");
            screen.draw(&format!("folder-{members}"));
        });
    }
    each(&ALL_LOOKS, |look, scale| {
        let screen = Screen::open(&three(), look, scale, |_| {});
        screen.click("qa-group-1");
        screen.click("qa-folder-more");
        screen.draw("folder-menu");
        screen.click("qa-menu-color");
        screen.draw("folder-colors");
        screen.key(Key::Escape);
        screen.click("qa-folder-more");
        screen.click("qa-menu-delete");
        screen.draw("delete");
        screen.key(Key::Escape);
        screen.key(Key::Escape);
        screen.click("qa-add");
        screen.draw("add-menu");
        screen.key(Key::Escape);
        screen.key(Key::DownArrow);
        screen.key(Key::RightArrow);
        screen.key(Key::RightArrow);
        screen.key(Key::RightArrow);
        screen.key(Key::Menu);
        screen.draw("item-menu");
    });
}

#[test]
fn dragging() {
    each(&ALL_LOOKS, |look, scale| {
        let screen = Screen::open(&three(), look, scale, |_| {});
        let from = screen.middle("qa-item-0-4", 0.5);
        for (name, id, along) in [
            ("drag-group", "qa-item-0-1", 0.5),
            ("drag-reorder", "qa-item-0-1", 0.05),
            ("drag-append", "qa-group-1", 0.5),
        ] {
            let to = screen.middle(id, along);
            screen.hold(from, to);
            screen.draw(name);
            screen.key(Key::Escape);
            screen.release(to);
        }
        let to = screen.middle("qa-item-0-1", 0.5);
        screen.hold(from, to);
        screen.release(to);
        screen.draw("named");
        screen.key(Key::Return);
        screen.draw("grouped");
        screen.click("qa-group-1");
        let from = screen.middle("qa-item-1-0", 0.5);
        let panel = screen.setup.element("qa-folder");
        let below = panel.absolute_position().y + panel.size().height + 40.0;
        let to = LogicalPosition::new(from.x, below);
        screen.hold(from, to);
        screen.draw("drag-out");
    });
}

/// The drag in the first row, the last column and the last row, and a long name being
/// typed at each side of the board.
#[test]
fn dragging_at_the_edges_and_long_names() {
    each(&MAIN_LOOKS, |look, scale| {
        let screen = Screen::open(&layout(23, &[]), look, scale, |_| {});
        let from = screen.middle("qa-item-0-8", 0.5);
        for (name, id) in [
            ("drag-first-row", "qa-item-0-1"),
            ("drag-last-column", "qa-item-0-11"),
            ("drag-last-row", "qa-item-0-20"),
        ] {
            let to = screen.middle(id, 0.5);
            screen.hold(from, to);
            screen.draw(name);
            screen.key(Key::Escape);
            screen.release(to);
        }
        for (name, id) in [("name-left", "qa-item-0-0"), ("name-right", "qa-item-0-5")] {
            screen.click_rename(id);
            for typed in " and a much longer name".chars() {
                screen.key(String::from(typed));
            }
            screen.draw(name);
            screen.key(Key::Escape);
        }
    });
}

#[test]
fn empty_states() {
    each(&MAIN_LOOKS, |look, scale| {
        Screen::open("version = 1\n", look, scale, |_| {}).draw("empty");
    });
}

#[test]
fn settings_button_top_bar() {
    let looks = [
        (Look::Light, 1.0),
        (Look::Dark, 1.0),
        (Look::Light, 1.25),
        (Look::Dark, 1.25),
    ];
    each(&looks, |look, scale| {
        // Smallest (few pins, no rail) and usual (23 pins, with rail).
        for (name, pins, show_tools) in [
            ("qa-settings-small", 4, false),
            ("qa-settings-usual", 23, true),
        ] {
            std::thread::spawn(move || {
                let screen = Screen::open(&layout(pins, &[]), look, scale, |setup| {
                    setup.host.show_tools.set(show_tools);
                });
                let gear = screen.setup.element("qa-open-settings");
                let add = screen.setup.element("qa-add");
                let filter = screen.setup.element("qa-filter");
                assert_eq!(
                    gear.accessible_label().as_deref(),
                    Some("Quick Access settings")
                );
                assert!(gear.size().width >= 32.0 && gear.size().height >= 32.0);
                assert!(
                    add.absolute_position().x + add.size().width < gear.absolute_position().x,
                    "{name}: Add overlaps gear"
                );
                assert!(
                    filter.absolute_position().x + filter.size().width < add.absolute_position().x,
                    "{name}: Filter overlaps Add"
                );
                screen.draw(name);
                // the hover plate of a tile, settled
                let tile = screen.setup.element("qa-item-0-1");
                let (at, size) = (tile.absolute_position(), tile.size());
                screen.setup.ui().window().dispatch_event(
                    slint::platform::WindowEvent::PointerMoved {
                        position: slint::LogicalPosition::new(
                            at.x + size.width / 2.0,
                            at.y + size.height / 2.0,
                        ),
                    },
                );
                screen.draw(&name.replace("settings", "hover"));
            })
            .join()
            .expect("settings bar drawn");
        }
    });
}

#[test]
fn small_icons_of_folders_at_each_scale() {
    let folders = [
        ("One", "neutral", 1, 0),
        ("Two", "neutral", 2, 1),
        ("Three", "blue", 3, 2),
        ("Four", "neutral", 4, 3),
        ("Many", "green", 7, 4),
    ];
    each(
        &[
            (Look::Dark, 1.0),
            (Look::Light, 1.25),
            (Look::Dark, 1.5),
            (Look::Light, 2.0),
            (Look::Contrast, 1.0),
            (Look::SolidDark, 1.0),
        ],
        |look, scale| {
            Screen::open(&layout(1, &folders), look, scale, |_| {}).draw("plates");
        },
    );
}

/// Renders a crisp 256x256 synthetic app icon (rounded badge with diagonal stripes and chevron).
fn high_detail_icon_256() -> IconImage {
    let side = 256_u32;
    let mut rgba = vec![0_u8; (side * side * 4) as usize];
    for y in 0..side {
        for x in 0..side {
            let fx = (x as f32 + 0.5) - 128.0;
            let fy = (y as f32 + 0.5) - 128.0;
            // Rounded square SDF (half-size 104, radius 36)
            let qx = fx.abs() - 68.0;
            let qy = fy.abs() - 68.0;
            let dist = (qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0)) - 36.0;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            let at = ((y * side + x) * 4) as usize;
            // Diagonal chevron band and crisp inner ring
            let diag = (fx + fy * 0.85).abs();
            let ring = (fx.hypot(fy) - 56.0).abs();
            let (r, g, b) = if ring < 7.0 {
                (250, 252, 255)
            } else if diag < 14.0 {
                (255, 206, 84)
            } else {
                let t = ((fx + fy + 208.0) / 416.0).clamp(0.0, 1.0);
                (
                    (36.0 + 40.0 * t) as u8,
                    (118.0 + 64.0 * t) as u8,
                    (224.0 - 30.0 * t) as u8,
                )
            };
            rgba[at..at + 4].copy_from_slice(&[r, g, b, (cov * 255.0).round() as u8]);
        }
    }
    IconImage {
        width: side,
        height: side,
        rgba,
    }
}

/// Composites an RGBA icon onto a neutral background (`bg`) at `target` px using either
/// nearest-neighbor (replicating Slint's software renderer on mismatched bitmaps) or exact 1:1.
fn blit_nn_on_bg(src: &IconImage, target: u32, bg: [u8; 3]) -> Vec<[u8; 3]> {
    let mut out = vec![bg; (target * target) as usize];
    for y in 0..target {
        let sy =
            ((y as usize) * (src.height as usize) / (target as usize)).min(src.height as usize - 1);
        for x in 0..target {
            let sx = ((x as usize) * (src.width as usize) / (target as usize))
                .min(src.width as usize - 1);
            let p = &src.rgba[(sy * src.width as usize + sx) * 4..];
            let a = f32::from(p[3]) / 255.0;
            let blend = |fg: u8, bgc: u8| {
                (f32::from(fg) * a + f32::from(bgc) * (1.0 - a))
                    .round()
                    .clamp(0.0, 255.0) as u8
            };
            out[(y * target + x) as usize] =
                [blend(p[0], bg[0]), blend(p[1], bg[1]), blend(p[2], bg[2])];
        }
    }
    out
}

fn write_side_by_side_zoom(
    folder: &std::path::Path,
    name: &str,
    before: &[[u8; 3]],
    after: &[[u8; 3]],
    side: u32,
    zoom: u32,
) {
    let gap = 16_u32;
    let pad = 12_u32;
    let panel = side * zoom;
    let w = pad * 2 + panel * 2 + gap;
    let h = pad * 2 + panel;
    let mut bytes = vec![235_u8; (w * h * 3) as usize];
    let paint = |bytes: &mut [u8], pixels: &[[u8; 3]], ox: u32| {
        for y in 0..side {
            for x in 0..side {
                let rgb = pixels[(y * side + x) as usize];
                for zy in 0..zoom {
                    for zx in 0..zoom {
                        let dx = ox + x * zoom + zx;
                        let dy = pad + y * zoom + zy;
                        let at = ((dy * w + dx) * 3) as usize;
                        bytes[at..at + 3].copy_from_slice(&rgb);
                    }
                }
            }
        }
    };
    paint(&mut bytes, before, pad);
    paint(&mut bytes, after, pad + panel + gap);
    std::fs::create_dir_all(folder).expect("shots dir");
    let file = std::fs::File::create(folder.join(format!("{name}.png"))).expect("crop png");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .expect("header")
        .write_image_data(&bytes)
        .expect("pixels");
}

#[test]
fn icon_sharpness_before_after_crops() {
    let bg = [244_u8, 245, 248];
    let src256 = high_detail_icon_256();
    // Cases: (name, old_source_px, drawn_target_px, zoom)
    let cases = [
        // Quick Access multi-group tile (32 logical px at 150% = 48 px): old loaded 60 px, Slint NN to 48 px
        ("crop-qa-groups-150-before-after", 60_u32, 48_u32, 5_u32),
        // Quick Access picker row (20 logical px at 150% = 30 px): old loaded 36 px, Slint NN to 30 px
        ("crop-qa-picker-150-before-after", 36_u32, 30_u32, 6_u32),
        // Quick Switch list row (22 logical px at 150% = 33 px): old loaded 96 px, Slint NN to 33 px
        ("crop-qs-row-150-before-after", 96_u32, 33_u32, 6_u32),
    ];
    for (name, old_px, target_px, zoom) in cases {
        let old_src = IconImage {
            width: old_px,
            height: old_px,
            rgba: tt_core::resample::resize_rgba(&src256.rgba, (256, 256), (old_px, old_px))
                .expect("old src"),
        };
        let new_src = IconImage {
            width: target_px,
            height: target_px,
            rgba: tt_core::resample::resize_rgba(&src256.rgba, (256, 256), (target_px, target_px))
                .expect("new src"),
        };
        let before = blit_nn_on_bg(&old_src, target_px, bg);
        let after = blit_nn_on_bg(&new_src, target_px, bg);
        assert_ne!(before, after, "{name}: before and after must differ");
        if let Some(folder) = std::env::var_os("TT_SHOTS") {
            write_side_by_side_zoom(
                std::path::Path::new(&folder),
                name,
                &before,
                &after,
                target_px,
                zoom,
            );
        }
    }

    // Real Windows notepad.exe icon at 125% (50 px tile): old unframed 48 px NN -> 50 px vs new exact 50 px
    if let Ok(root) = std::env::var("SystemRoot") {
        let target =
            ShellTarget::File(std::path::PathBuf::from(root).join(r"System32\notepad.exe"));
        if let tt_win::shell_items::Icon::Image(exact50) =
            tt_win::shell_items::load_icon(&target, 50)
        {
            assert_eq!((exact50.width, exact50.height), (50, 50));
            if let tt_win::shell_items::Icon::Image(legacy48) =
                tt_win::shell_items::load_icon(&target, 48)
            {
                let before = blit_nn_on_bg(&legacy48, 50, bg);
                let after = blit_nn_on_bg(&exact50, 50, bg);
                if let Some(folder) = std::env::var_os("TT_SHOTS") {
                    write_side_by_side_zoom(
                        std::path::Path::new(&folder),
                        "crop-notepad-125-before-after",
                        &before,
                        &after,
                        50,
                        5,
                    );
                }
            }
        }
    }
}
