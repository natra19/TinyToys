//! Smooth hover animation in Quick Access: real partial repaint into a single reused buffer
//! with a manual clock, in light and dark themes.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{Key, Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, PhysicalSize};
use tt_win::shell_items::{IconImage, ShellTarget};

use super::fake::Setup;
use crate::desktop::Signal;
use crate::ui::Tokens;

const FRAME: u64 = 16;

struct Clocked(Rc<MinimalSoftwareWindow>, Rc<Cell<Duration>>);

impl Platform for Clocked {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }

    fn duration_since_start(&self) -> Duration {
        self.1.get()
    }
}

#[derive(Clone, Copy, Debug)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    fn center(self) -> LogicalPosition {
        LogicalPosition::new(self.x + self.w * 0.5, self.y + self.h * 0.5)
    }
}

fn synthetic_icon(seed: usize) -> IconImage {
    const COLORS: [[u8; 3]; 4] = [
        [43, 122, 204],
        [139, 92, 196],
        [47, 133, 90],
        [196, 77, 136],
    ];
    let color = COLORS[seed % COLORS.len()];
    let side = 40_i32;
    let mut rgba = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        for x in 0..side {
            let dx = x - 20;
            let dy = y - 20;
            let inside = dx.abs() < 16 && dy.abs() < 16;
            let dot = dx * dx + dy * dy <= 36;
            let pixel = if dot { [255, 255, 255] } else { color };
            rgba.extend_from_slice(&pixel);
            rgba.push(if inside { 255 } else { 0 });
        }
    }
    IconImage {
        width: side as u32,
        height: side as u32,
        rgba,
    }
}

fn board_layout() -> String {
    let mut text = "version = 1\n[[group]]\nname = \"Pinned\"\nloose = true\n".to_owned();
    for name in ["Alpha", "Beta", "Gamma", "Delta"] {
        text +=
            &format!("[[group.item]]\ntype = \"app\"\napp_id = \"{name}\"\nname = \"{name}\"\n");
    }
    text
}

struct Desk {
    screen: Rc<MinimalSoftwareWindow>,
    clock: Rc<Cell<Duration>>,
    setup: Setup,
    size: (usize, usize),
    frame: Vec<PremultipliedRgbaColor>,
}

impl Desk {
    fn open(dark: bool, motion: bool, initial_pointer: Option<usize>) -> Self {
        let screen = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
        let clock = Rc::new(Cell::new(Duration::ZERO));
        slint::platform::set_platform(Box::new(Clocked(screen.clone(), clock.clone())))
            .expect("a new thread");

        let setup = Setup::closed(Some(&board_layout()));
        setup.host.dark.set(dark);
        setup.desktop.motion.set(motion);
        {
            let mut disk = setup.desktop.shell.0.lock().expect("fake");
            for (i, app) in ["Alpha", "Beta", "Gamma", "Delta"].iter().enumerate() {
                disk.icons
                    .insert(ShellTarget::App((*app).to_owned()), synthetic_icon(i));
            }
        }

        setup.popup.toggle(Instant::now());
        Self::drain_jobs(&setup);
        let ui = setup.ui();
        ui.global::<Tokens<'_>>().set_glass(true);
        let (w, h) = setup.qa(|qa| (qa.get_width() as usize, qa.get_height() as usize));
        screen.set_size(PhysicalSize::new(w as u32, h as u32));

        let mut desk = Self {
            screen,
            clock,
            setup,
            size: (w, h),
            frame: vec![PremultipliedRgbaColor::default(); w * h],
        };
        // Signal Focused without advancing the hover-ready timer yet so initial pointer
        // placement during opening can be tested cleanly.
        let signal = desk.setup.desktop.signal.borrow().clone().expect("shown");
        signal(Signal::Focused(7));
        Self::drain_jobs(&desk.setup);
        desk.draw();

        if let Some(tile_idx) = initial_pointer {
            let tile = desk.tile_rect(tile_idx);
            desk.pointer(tile.center());
            desk.draw();
        }
        desk
    }

    fn drain_jobs(setup: &Setup) {
        for _ in 0..200 {
            let job = setup.desktop.jobs.borrow_mut().pop_front();
            let posted = setup.desktop.posted.lock().expect("fake").pop_front();
            let idle = job.is_none() && posted.is_none();
            if let Some(job) = job {
                job();
            }
            if let Some(job) = posted {
                job();
            }
            if idle {
                break;
            }
        }
    }

    fn settle_open(&mut self) {
        self.step(FRAME);
        self.wait(64);
    }

    fn step(&mut self, millis: u64) -> bool {
        let next = self.clock.get() + Duration::from_millis(millis);
        self.clock.set(next);
        slint::platform::update_timers_and_animations();
        self.draw()
    }

    fn wait(&mut self, millis: u64) {
        let mut left = millis;
        while left > 0 {
            let by = left.min(FRAME);
            left -= by;
            self.step(by);
        }
    }

    fn draw(&mut self) -> bool {
        let (frame, width) = (&mut self.frame, self.size.0);
        self.screen.draw_if_needed(|renderer| {
            renderer.render(frame, width);
        })
    }

    fn pointer(&mut self, position: LogicalPosition) {
        self.screen
            .dispatch_event(WindowEvent::PointerMoved { position });
    }

    fn tile_rect(&self, index: usize) -> Rect {
        let el = self.setup.element(&format!("qa-item-0-{index}"));
        let at = el.absolute_position();
        let sz = el.size();
        Rect {
            x: at.x,
            y: at.y,
            w: sz.width,
            h: sz.height,
        }
    }

    /// Opaque interior pixels of the synthetic 40x40 icon inside a tile: since the hover plate
    /// sits behind the icon, these pixels must stay bit-for-bit identical in every frame.
    fn icon_pixels(&self, tile: Rect) -> Vec<[u8; 4]> {
        let (icon_y, icon_side) = self
            .setup
            .qa(|qa| (qa.get_tile_icon_y(), qa.get_tile_icon()));
        let cx = (tile.x + tile.w * 0.5).round() as usize;
        let cy = (tile.y + icon_y + icon_side * 0.5).round() as usize;
        let mut out = Vec::new();
        for y in (cy - 12)..=(cy + 12) {
            for x in (cx - 12)..=(cx + 12) {
                let p = self.pixel(x, y);
                assert_eq!(p[3], 255, "expected opaque icon pixel at ({x},{y})");
                out.push(p);
            }
        }
        out
    }

    /// Pixels belonging to the tile's label text (below the icon, y+64..bottom).
    fn name_pixels(&self, tile: Rect) -> Vec<(usize, usize)> {
        let lum = |p: PremultipliedRgbaColor| {
            let grey = (u32::from(p.red) + u32::from(p.green) + u32::from(p.blue)) / 3;
            (grey + (255 - u32::from(p.alpha)) / 2) as i32
        };
        let xs = (tile.x as usize + 6)..(tile.x + tile.w) as usize - 6;
        let ys = (tile.y as usize + 64)..(tile.y + tile.h) as usize - 4;
        let at = |x: usize, y: usize| lum(self.frame[y * self.size.0 + x]);
        let mut counts = [0usize; 256];
        for y in ys.clone() {
            for x in xs.clone() {
                counts[at(x, y).clamp(0, 255) as usize] += 1;
            }
        }
        let ground = (0..256).max_by_key(|&v| counts[v]).unwrap_or(0) as i32;
        let strongest = ys
            .clone()
            .flat_map(|y| xs.clone().map(move |x| (x, y)))
            .map(|(x, y)| (at(x, y) - ground).abs())
            .max()
            .unwrap_or(0);
        let mut out = Vec::new();
        for y in ys {
            for x in xs.clone() {
                if (at(x, y) - ground).abs() * 2 > strongest {
                    out.push((x, y));
                }
            }
        }
        out
    }

    fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        rgba(&self.frame[y * self.size.0 + x])
    }
}

fn rgba(p: &PremultipliedRgbaColor) -> [u8; 4] {
    [p.red, p.green, p.blue, p.alpha]
}

fn same_frame(a: &[PremultipliedRgbaColor], b: &[PremultipliedRgbaColor]) -> bool {
    a.iter().map(rgba).eq(b.iter().map(rgba))
}

fn on_thread<T: Send + 'static>(run: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::spawn(run).join().expect("hover test thread")
}

#[test]
fn moving_between_tiles_fades_and_grows_within_the_two_tiles_only() {
    for dark in [false, true] {
        // Reference frames rendered without motion (tile 1 hovered, then tile 2 hovered).
        let (ref_tile1, ref_tile2) = on_thread(move || {
            let mut desk = Desk::open(dark, false, None);
            desk.settle_open();
            let t1 = desk.tile_rect(1);
            let t2 = desk.tile_rect(2);
            desk.pointer(t1.center());
            desk.step(FRAME);
            let f1 = desk.frame.clone();
            desk.pointer(t2.center());
            desk.step(FRAME);
            let f2 = desk.frame.clone();
            (f1, f2)
        });

        on_thread(move || {
            let mut desk = Desk::open(dark, true, None);
            desk.settle_open();
            assert!(desk.setup.qa(|qa| qa.get_hover_ready()));

            let t1 = desk.tile_rect(1);
            let t2 = desk.tile_rect(2);
            let base_icon1 = desk.icon_pixels(t1);
            let base_icon2 = desk.icon_pixels(t2);
            let base_name1 = desk.name_pixels(t1);
            let base_name2 = desk.name_pixels(t2);
            // Middle of the top 4 px growth band (clear of the 12 px corner radius):
            // outside when inset == 4 px, inside when full size (inset == 0 px).
            let top_edge1 = ((t1.x + t1.w * 0.5) as usize, t1.y as usize + 1);
            let base_edge1 = desk.pixel(top_edge1.0, top_edge1.1);
            assert!(!base_name1.is_empty() && !base_name2.is_empty());

            // Enter tile 1: grows and fades in over 130 ms, only touching tile 1.
            desk.pointer(t1.center());
            let mut mid_enter_differs = false;
            for step in 1..=10 {
                let before = desk.frame.clone();
                desk.step(FRAME);
                for (i, (a, b)) in before.iter().zip(&desk.frame).enumerate() {
                    if rgba(a) != rgba(b) {
                        let (px, py) = ((i % desk.size.0) as f32, (i / desk.size.0) as f32);
                        assert!(
                            t1.contains(px, py),
                            "dark={dark} enter step {step}: pixel ({px},{py}) changed outside tile 1 {t1:?}"
                        );
                    }
                }
                if step == 3 && !same_frame(&desk.frame, &ref_tile1) {
                    mid_enter_differs = true;
                }
                assert_eq!(
                    desk.icon_pixels(t1),
                    base_icon1,
                    "dark={dark} enter step {step}: tile 1 icon changed"
                );
                let name1 = desk.name_pixels(t1);
                let drift = name1.iter().filter(|p| !base_name1.contains(p)).count()
                    + base_name1.iter().filter(|p| !name1.contains(p)).count();
                assert!(
                    drift * 8 <= base_name1.len(),
                    "dark={dark} enter step {step}: tile 1 name moved ({drift} of {})",
                    base_name1.len()
                );
            }
            assert!(mid_enter_differs, "dark={dark}: enter did not animate");
            assert!(
                same_frame(&desk.frame, &ref_tile1),
                "dark={dark}: settled enter frame differs from no-motion frame"
            );

            // Move from tile 1 to tile 2: only tiles 1 and 2 change on any frame;
            // tile 1 stays full size while fading out (outer edge stays painted mid-leave).
            desk.pointer(t2.center());
            let mut saw_full_size_leave = false;
            for step in 1..=15 {
                let before = desk.frame.clone();
                desk.step(FRAME);
                for (i, (a, b)) in before.iter().zip(&desk.frame).enumerate() {
                    if rgba(a) != rgba(b) {
                        let (px, py) = ((i % desk.size.0) as f32, (i / desk.size.0) as f32);
                        assert!(
                            t1.contains(px, py) || t2.contains(px, py),
                            "dark={dark} move step {step}: pixel ({px},{py}) changed outside {t1:?} and {t2:?}"
                        );
                    }
                }
                // At ~80 ms (step 5), tile 1 is mid fade-out and its outer top edge
                // (inside the 4 px growth band) must still be tinted, not snapped back.
                if step == 5 {
                    let edge_mid = desk.pixel(top_edge1.0, top_edge1.1);
                    if edge_mid != base_edge1 {
                        saw_full_size_leave = true;
                    }
                }
                assert_eq!(
                    desk.icon_pixels(t1),
                    base_icon1,
                    "dark={dark} move step {step}: tile 1 icon changed"
                );
                assert_eq!(
                    desk.icon_pixels(t2),
                    base_icon2,
                    "dark={dark} move step {step}: tile 2 icon changed"
                );
                for (tile, base_name, label) in
                    [(t1, &base_name1, "tile 1"), (t2, &base_name2, "tile 2")]
                {
                    let name = desk.name_pixels(tile);
                    let drift = name.iter().filter(|p| !base_name.contains(p)).count()
                        + base_name.iter().filter(|p| !name.contains(p)).count();
                    assert!(
                        drift * 8 <= base_name.len(),
                        "dark={dark} move step {step}: {label} name moved ({drift} of {})",
                        base_name.len()
                    );
                }
            }
            assert!(
                saw_full_size_leave,
                "dark={dark}: leaving tile shrank instead of fading out at full size"
            );
            assert!(
                same_frame(&desk.frame, &ref_tile2),
                "dark={dark}: settled move frame differs from no-motion frame"
            );

            // 300 ms after resting on tile 2: zero redraws occur.
            desk.wait(300);
            let before_idle = desk.frame.clone();
            let redrew = desk.step(FRAME);
            assert!(
                !redrew,
                "dark={dark}: unexpected redraw after resting 300 ms"
            );
            assert!(same_frame(&desk.frame, &before_idle));
        });
    }
}

#[test]
fn motion_off_changes_in_one_frame_and_opening_under_pointer_does_not_animate() {
    for dark in [false, true] {
        // Motion off: reaches final hovered pixels in one frame, then stops redrawing.
        let ref_hovered = on_thread(move || {
            let mut desk = Desk::open(dark, false, None);
            desk.settle_open();
            let t1 = desk.tile_rect(1);
            desk.pointer(t1.center());
            assert!(desk.step(FRAME), "dark={dark}: expected one frame on hover");
            let first = desk.frame.clone();
            desk.wait(200);
            assert!(
                same_frame(&first, &desk.frame),
                "dark={dark}: motion off must reach the final hovered pixels in one frame"
            );
            assert!(
                !desk.step(FRAME),
                "dark={dark}: motion off must not keep redrawing"
            );
            first
        });

        // Opening with pointer already resting on tile 1: shows final hover immediately,
        // no animation runs while opening.
        on_thread(move || {
            let mut desk = Desk::open(dark, true, Some(1));
            assert!(
                same_frame(&desk.frame, &ref_hovered),
                "dark={dark}: initial hover during open did not land on settled frame at once"
            );
            // Flipping hover-ready on the first tick must not trigger any animation redraw.
            let before = desk.frame.clone();
            desk.step(FRAME);
            assert!(
                same_frame(&desk.frame, &before),
                "dark={dark}: opening under pointer animated"
            );
            assert!(desk.setup.qa(|qa| qa.get_hover_ready()));
            assert!(!desk.step(FRAME));
        });
    }
}

#[test]
fn keyboard_selection_shows_immediately_without_hover_fade() {
    on_thread(|| {
        let mut desk = Desk::open(false, true, None);
        desk.settle_open();
        let t1 = desk.tile_rect(1);
        desk.pointer(t1.center());
        desk.wait(200);
        // Move keyboard selection onto tile 1 (Down into board, Right to tile 1).
        desk.setup.key(Key::DownArrow);
        desk.setup.key(Key::RightArrow);
        desk.step(FRAME);
        assert_eq!(desk.setup.selected(), "Beta");
        // Selection mark settles and no hover plate stays active underneath.
        desk.wait(300);
        assert!(!desk.step(FRAME));
    });
}

#[test]
fn a_menu_entry_left_by_the_keyboard_is_not_faded_out() {
    for dark in [false, true] {
        on_thread(move || {
            let mut desk = Desk::open(dark, true, None);
            desk.settle_open();
            desk.setup.key(Key::DownArrow);
            desk.setup.key(Key::Menu);
            desk.wait(300);
            desk.setup.element("qa-menu");
            let first = desk.frame.clone();
            desk.setup.key(Key::DownArrow);
            assert!(
                desk.step(FRAME),
                "dark={dark}: the menu did not open or move"
            );
            assert!(!same_frame(&desk.frame, &first));
            assert!(
                !desk.step(FRAME),
                "dark={dark}: the entry left behind is fading"
            );
        });
    }
}
