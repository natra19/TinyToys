//! Software-renderer frame timing bench for Quick Switch (run in `--release` with
//! `--ignored --nocapture`). Never opens a real window.
//!
//! Measures 12 and 35 windows at 100, 125, 150 and 200 % for every layout (`list`,
//! `thumbnails`, `compact`, `columns`) during animated key steps (column widen / app unfold /
//! marker slide). Goal: < 8 ms median and < 16 ms worst per frame.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::winit_030::winit::keyboard::NamedKey;
use slint::{ComponentHandle, PhysicalSize};
use tt_core::settings::SwitcherLayout;
use tt_core::switcher::{Open, Snapshot, app_identity};
use tt_ui::pictures;
use tt_win::process::Icon;
use tt_win::window_style::Rect;

use super::fake::{Harness, fake_tabs, snapshot};
use crate::system::{IconSet, IconSizes, Loaded, Screen, SizedIcon};
use crate::ui::{SwitcherData, Tokens};

struct ClockPlatform(Rc<MinimalSoftwareWindow>, Rc<Cell<Duration>>);

impl Platform for ClockPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }

    fn duration_since_start(&self) -> Duration {
        self.1.get()
    }
}

fn synthetic_icon(seed: usize) -> Icon {
    const COLORS: [[u8; 3]; 8] = [
        [122, 94, 168],
        [63, 123, 182],
        [185, 138, 38],
        [194, 99, 90],
        [91, 100, 115],
        [63, 138, 112],
        [54, 127, 150],
        [111, 127, 44],
    ];
    let color = COLORS[seed % COLORS.len()];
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

fn fixture(big: bool) -> Snapshot {
    let counts: &[(&str, usize)] = if big {
        &[
            ("Visual Studio Code", 6),
            ("Microsoft Edge", 6),
            ("File Explorer", 5),
            ("Excel", 4),
            ("Notion", 4),
            ("Outlook", 4),
            ("Word", 3),
            ("Teams", 3),
        ]
    } else {
        &[
            ("Visual Studio Code", 3),
            ("Microsoft Edge", 3),
            ("File Explorer", 2),
            ("Excel", 2),
            ("Notion", 1),
            ("Outlook", 1),
        ]
    };
    let mut rows = Vec::new();
    for &(app, n) in counts {
        for i in 0..n {
            rows.push((
                rows.len() as isize + 1,
                app,
                format!("Window {i} · Project {app}"),
            ));
        }
    }
    let refs: Vec<(isize, &str, &str)> = rows.iter().map(|r| (r.0, r.1, r.2.as_str())).collect();
    snapshot(&refs)
}

fn measure_one(layout: SwitcherLayout, big: bool, scale: f32) {
    let screen = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
    let clock = Rc::new(Cell::new(Duration::ZERO));
    slint::platform::set_platform(Box::new(ClockPlatform(screen.clone(), clock.clone())))
        .expect("fresh thread");

    let windows = fixture(big);
    let h = Harness::on_this_platform(windows.clone());
    h.host.layout.set(layout);
    h.host.dark.set(true);
    h.fake.motion.set(true);
    // Keep a realistic desktop work area scaled for DPI (2560x1440 at 150-200%, 1920x1080 at 100-125%).
    let (work_w, work_h) = if scale >= 1.75 {
        (3840, 2064)
    } else if scale >= 1.5 {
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
    h.opening().ui.global::<Tokens<'_>>().set_glass(true);

    // Load 1:1 pre-resampled icons.
    if let Some(deliver) = h.fake.deliver.borrow_mut().take() {
        let sizes = h.fake.icon_sizes.get().unwrap_or(IconSizes {
            row: 22,
            caption: 40,
            preview: 64,
        });
        let variant = |base: &Icon, side: u32| {
            let rgba =
                tt_core::resample::resize_rgba(&base.rgba, (base.width, base.height), (side, side))
                    .unwrap_or_else(|| base.rgba.clone());
            let icon = Icon {
                width: side,
                height: side,
                rgba,
            };
            let shadow = pictures::contact_shadow(&icon.rgba, icon.width, icon.height);
            SizedIcon { icon, shadow }
        };
        let mut seen = Vec::new();
        for (i, w) in windows.windows.iter().enumerate() {
            let id = app_identity(w);
            if !seen.contains(&id) {
                seen.push(id.clone());
                let base = synthetic_icon(i);
                deliver(Loaded::Icon(Box::new(IconSet {
                    identity: id,
                    row: variant(&base, sizes.row),
                    caption: variant(&base, sizes.caption),
                    preview: variant(&base, sizes.preview),
                })));
            }
        }
        h.opening().ui.global::<SwitcherData<'_>>().invoke_loaded();
    }

    let ui = h.opening().ui.clone_strong();
    let data = ui.global::<SwitcherData<'_>>();
    let pw = (data.get_width() * scale).round() as u32;
    let ph = (data.get_height() * scale).round() as u32;
    screen.set_size(PhysicalSize::new(pw, ph));
    let mut buf = vec![PremultipliedRgbaColor::default(); (pw * ph) as usize];
    let total_px = (pw * ph) as f64;

    // Settle opening fade completely before sampling animation frames.
    clock.set(Duration::from_millis(500));
    slint::platform::update_timers_and_animations();
    screen.request_redraw();
    screen.draw_if_needed(|renderer| {
        renderer.render(&mut buf, pw as usize);
    });

    // Trigger 3 transitions (column change in Columns, app unfold in List/Compact, card move in Thumbnails)
    // and sample every 16 ms frame of each 130 ms animation.
    let mut frame_us: Vec<u128> = Vec::new();
    let mut dirty_pcts: Vec<f64> = Vec::new();
    let step_key = match layout {
        SwitcherLayout::Columns => NamedKey::ArrowRight,
        SwitcherLayout::List | SwitcherLayout::Compact => NamedKey::ArrowDown,
        SwitcherLayout::Thumbnails => NamedKey::ArrowRight,
    };

    for _ in 0..4 {
        // In List/Compact, step enough times to cross an app boundary and trigger unfold+fold.
        let taps = match layout {
            SwitcherLayout::List | SwitcherLayout::Compact => 3,
            _ => 1,
        };
        for _ in 0..taps {
            h.key(step_key);
        }
        for _ in 0..9 {
            clock.set(clock.get() + Duration::from_millis(16));
            slint::platform::update_timers_and_animations();
            let mut dirty_px = 0u64;
            let mut drew = false;
            let t0 = Instant::now();
            screen.draw_if_needed(|renderer| {
                drew = true;
                let region = renderer.render(&mut buf, pw as usize);
                for (_, sz) in region.iter() {
                    dirty_px += u64::from(sz.width) * u64::from(sz.height);
                }
            });
            if drew {
                frame_us.push(t0.elapsed().as_micros());
                dirty_pcts.push((dirty_px as f64 / total_px) * 100.0);
            }
        }
    }

    frame_us.sort_unstable();
    let median_ms = if frame_us.is_empty() {
        0.0
    } else {
        frame_us[frame_us.len() / 2] as f64 / 1000.0
    };
    let worst_ms = frame_us.last().copied().unwrap_or(0) as f64 / 1000.0;
    let avg_dirty = if dirty_pcts.is_empty() {
        0.0
    } else {
        dirty_pcts.iter().sum::<f64>() / dirty_pcts.len() as f64
    };
    let lname = match layout {
        SwitcherLayout::List => "list",
        SwitcherLayout::Thumbnails => "thumbnails",
        SwitcherLayout::Compact => "compact",
        SwitcherLayout::Columns => "columns",
    };
    let tag = if big { "35w" } else { "12w" };
    println!(
        "{lname:<10} | {tag:<3} | {:>3}% | {:>4}x{:<4} | frames {:>2} | median {:>5.2} ms | worst {:>5.2} ms | avg dirty {:>5.1}%",
        (scale * 100.0) as u32,
        pw,
        ph,
        frame_us.len(),
        median_ms,
        worst_ms,
        avg_dirty,
    );
}

fn fixture_with_browsers(big: bool) -> Snapshot {
    let mut snap = fixture(big);
    // Mark first two windows as chrome.exe (same PID) so tabs load on them.
    for w in snap.windows.iter_mut().take(2) {
        w.pid = 100;
        w.exe = Some(std::path::PathBuf::from(r"C:\Program Files\chrome.exe"));
        w.description = Some("Google Chrome".into());
    }
    snap
}

fn bench_tabs(count: usize) -> crate::system::ReadTabs {
    let items: Vec<(String, bool)> = (0..count)
        .map(|i| (format!("Browser tab {:02} · Documentation", i + 1), i == 1))
        .collect();
    let refs: Vec<(&str, bool)> = items.iter().map(|(t, a)| (t.as_str(), *a)).collect();
    fake_tabs(&refs, count > 20)
}

fn measure_one_with_tabs(layout: SwitcherLayout, big: bool, scale: f32) {
    let screen = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
    let clock = Rc::new(Cell::new(Duration::ZERO));
    slint::platform::set_platform(Box::new(ClockPlatform(screen.clone(), clock.clone())))
        .expect("fresh thread");

    let windows = fixture_with_browsers(big);
    let h = Harness::on_this_platform(windows.clone());
    h.host.layout.set(layout);
    h.host.dark.set(true);
    h.fake.motion.set(true);
    let (work_w, work_h) = if scale >= 1.75 {
        (3840, 2064)
    } else if scale >= 1.5 {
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
    h.opening().ui.global::<Tokens<'_>>().set_glass(true);

    if let Some(deliver) = h.fake.deliver.borrow_mut().take() {
        let sizes = h.fake.icon_sizes.get().unwrap_or(IconSizes {
            row: 22,
            caption: 40,
            preview: 64,
        });
        let variant = |base: &Icon, side: u32| {
            let rgba =
                tt_core::resample::resize_rgba(&base.rgba, (base.width, base.height), (side, side))
                    .unwrap_or_else(|| base.rgba.clone());
            let icon = Icon {
                width: side,
                height: side,
                rgba,
            };
            let shadow = pictures::contact_shadow(&icon.rgba, icon.width, icon.height);
            SizedIcon { icon, shadow }
        };
        let mut seen = Vec::new();
        for (i, w) in windows.windows.iter().enumerate() {
            let id = app_identity(w);
            if !seen.contains(&id) {
                seen.push(id.clone());
                let base = synthetic_icon(i);
                deliver(Loaded::Icon(Box::new(IconSet {
                    identity: id,
                    row: variant(&base, sizes.row),
                    caption: variant(&base, sizes.caption),
                    preview: variant(&base, sizes.preview),
                })));
            }
        }
        h.opening().ui.global::<SwitcherData<'_>>().invoke_loaded();
    }

    let ui = h.opening().ui.clone_strong();
    let data = ui.global::<SwitcherData<'_>>();
    let pw = (data.get_width() * scale).round() as u32;
    let ph = (data.get_height() * scale).round() as u32;
    screen.set_size(PhysicalSize::new(pw, ph));
    let mut buf = vec![PremultipliedRgbaColor::default(); (pw * ph) as usize];
    let total_px = (pw * ph) as f64;

    // Settle opening fade and trigger 80 ms tab dwell, then deliver 40 + 3 tabs.
    clock.set(Duration::from_millis(600));
    slint::platform::update_timers_and_animations();
    h.deliver_tabs(2, bench_tabs(40));
    h.deliver_tabs(1, bench_tabs(3));
    clock.set(Duration::from_millis(900));
    slint::platform::update_timers_and_animations();
    screen.request_redraw();
    screen.draw_if_needed(|renderer| {
        renderer.render(&mut buf, pw as usize);
    });

    let mut frame_us: Vec<u128> = Vec::new();
    let mut dirty_pcts: Vec<f64> = Vec::new();
    for step in 0..4 {
        let key = if step % 2 == 0 {
            NamedKey::ArrowDown
        } else if layout == SwitcherLayout::Columns {
            NamedKey::ArrowRight
        } else {
            NamedKey::ArrowDown
        };
        h.key(key);
        for _ in 0..9 {
            clock.set(clock.get() + Duration::from_millis(16));
            slint::platform::update_timers_and_animations();
            let mut dirty_px = 0u64;
            let mut drew = false;
            let t0 = Instant::now();
            screen.draw_if_needed(|renderer| {
                drew = true;
                let region = renderer.render(&mut buf, pw as usize);
                for (_, sz) in region.iter() {
                    dirty_px += u64::from(sz.width) * u64::from(sz.height);
                }
            });
            if drew {
                frame_us.push(t0.elapsed().as_micros());
                dirty_pcts.push((dirty_px as f64 / total_px) * 100.0);
            }
        }
    }

    frame_us.sort_unstable();
    let median_ms = if frame_us.is_empty() {
        0.0
    } else {
        frame_us[frame_us.len() / 2] as f64 / 1000.0
    };
    let worst_ms = frame_us.last().copied().unwrap_or(0) as f64 / 1000.0;
    let avg_dirty = if dirty_pcts.is_empty() {
        0.0
    } else {
        dirty_pcts.iter().sum::<f64>() / dirty_pcts.len() as f64
    };
    let lname = match layout {
        SwitcherLayout::List => "list+tabs",
        SwitcherLayout::Compact => "compact+tb",
        SwitcherLayout::Columns => "cols+tabs",
        SwitcherLayout::Thumbnails => "thumbnails",
    };
    let tag = if big { "35w" } else { "12w" };
    println!(
        "{lname:<10} | {tag:<3} | {:>3}% | {:>4}x{:<4} | frames {:>2} | median {:>5.2} ms | worst {:>5.2} ms | avg dirty {:>5.1}%",
        (scale * 100.0) as u32,
        pw,
        ph,
        frame_us.len(),
        median_ms,
        worst_ms,
        avg_dirty,
    );
}

#[test]
#[ignore = "opt-in release software-renderer frame bench with tabs (--release -- --ignored --nocapture)"]
fn measure_frames_with_tabs() {
    println!(
        "layout     | win | dpi  | phys      | frames    | median ms     | worst ms     | avg dirty"
    );
    for layout in [
        SwitcherLayout::List,
        SwitcherLayout::Compact,
        SwitcherLayout::Columns,
    ] {
        for big in [false, true] {
            for scale in [1.0f32, 1.25, 1.5, 2.0] {
                std::thread::spawn(move || measure_one_with_tabs(layout, big, scale))
                    .join()
                    .expect("measured");
            }
        }
    }
}

#[test]
#[ignore = "opt-in release software-renderer frame bench (--release -- --ignored --nocapture)"]
fn measure_frames() {
    println!(
        "layout     | win | dpi  | phys      | frames    | median ms     | worst ms     | avg dirty"
    );
    for layout in [
        SwitcherLayout::List,
        SwitcherLayout::Compact,
        SwitcherLayout::Columns,
        SwitcherLayout::Thumbnails,
    ] {
        for big in [false, true] {
            for scale in [1.0f32, 1.25, 1.5, 2.0] {
                std::thread::spawn(move || measure_one(layout, big, scale))
                    .join()
                    .expect("measured");
            }
        }
    }
}

/// Real-desktop measurement of the zooming previews (run ONLY with explicit user consent):
/// creates 5 plain-colour source windows owned by this test, opens Quick Switch in `Columns`
/// mode listing only those 5 windows, drives 10 column changes (neighbours, first-to-last,
/// and a 60 ms retarget), reads ONLY our own popup's 1-pixel preview scan line per frame,
/// and prints how far picture and column are apart per frame plus DWM thumbnail update times.
/// Always closes its windows and ends within 30 s.
#[test]
#[ignore = "real-desktop measurement of Columns DWM thumbnail zoom vs Slint columns (do not run unattended)"]
fn measure_columns_zoom_on_desktop() {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use slint::winit_030::WinitWindowAccessor;
    use slint::winit_030::winit::event_loop::EventLoop;
    use slint::winit_030::winit::platform::windows::EventLoopBuilderExtWindows;
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use slint::{Color, Model, PhysicalPosition};
    use tt_core::switcher::RawWindow;
    use tt_core::{Appearance, Modifiers, Rgb};
    use tt_win::app_tabs::{CancelToken, StartRead};
    use tt_win::windows_list::WindowState;

    use crate::keys::Stroke;
    use crate::system::{Deliver, IconJob, Live, PreviewHandle, ReadTabs, Ready, System, TabToken};
    use crate::{Host, Switcher};

    slint::slint! {
        #[edition = "1.19"]
        export component ColourSourceWindow inherits Window {
            in property <color> fill;
            no-frame: true;
            width: 320px;
            height: 180px;
            background: fill;
        }
    }

    const OVERALL_LIMIT: Duration = Duration::from_secs(30);
    const COLOURS: [[u8; 3]; 5] = [
        [230, 30, 60],
        [30, 195, 70],
        [30, 100, 235],
        [235, 190, 20],
        [195, 45, 220],
    ];
    const APP_NAMES: [&str; 5] = ["RedApp", "GreenApp", "BlueApp", "GoldApp", "VioletApp"];

    struct DesktopHost;
    impl Host for DesktopHost {
        fn appearance(&self) -> Appearance {
            Appearance {
                dark: false,
                accent: Rgb(0, 95, 184),
                high_contrast: None,
            }
        }
        fn layout(&self) -> SwitcherLayout {
            SwitcherLayout::Columns
        }
        fn show_tabs(&self) -> bool {
            false
        }
        fn notice(&self, _text: &str) {}
        fn excluded_windows(&self) -> Vec<isize> {
            Vec::new()
        }
        fn close_quick_access(&self) -> Option<isize> {
            None
        }
        fn open_settings(&self) {}
    }

    struct TimedHandle {
        inner: Box<dyn PreviewHandle>,
        update_us: Rc<RefCell<Vec<u128>>>,
    }
    impl PreviewHandle for TimedHandle {
        fn update(&self, area: tt_core::switcher::RectF, scale: f32, opacity: u8) {
            let t0 = Instant::now();
            self.inner.update(area, scale, opacity);
            self.update_us.borrow_mut().push(t0.elapsed().as_micros());
        }
        fn set_opacity(&self, opacity: u8) {
            let t0 = Instant::now();
            self.inner.set_opacity(opacity);
            self.update_us.borrow_mut().push(t0.elapsed().as_micros());
        }
        fn hide(&self) {
            let t0 = Instant::now();
            self.inner.hide();
            self.update_us.borrow_mut().push(t0.elapsed().as_micros());
        }
    }

    struct MeasuredLive {
        live: Live,
        snapshot: RefCell<Snapshot>,
        update_us: Rc<RefCell<Vec<u128>>>,
    }
    impl System for MeasuredLive {
        fn read(&self) -> Option<Snapshot> {
            Some(self.snapshot.borrow().clone())
        }
        fn load(&self, _icons: Vec<IconJob>, _sizes: IconSizes, _deliver: Deliver) {}
        fn screen(&self) -> Option<Screen> {
            self.live.screen()
        }
        fn show(
            &self,
            ui: &crate::ui::SwitcherWindow,
            at: Rect,
            ready: Ready,
        ) -> Result<(), slint::PlatformError> {
            self.live.show(ui, at, ready)
        }
        fn reveal(&self, window: isize, at: Rect) {
            self.live.reveal(window, at);
        }
        fn set_alpha(&self, window: isize, alpha: u8) {
            self.live.set_alpha(window, alpha);
        }
        fn activate(&self, window: isize) -> bool {
            self.live.activate(window)
        }
        fn state(&self, window: isize, pid: u32) -> WindowState {
            self.live.state(window, pid)
        }
        fn is_elevated(&self, _window: isize) -> bool {
            false
        }
        fn is_foreground(&self, window: isize) -> bool {
            self.live.is_foreground(window)
        }
        fn held(&self) -> Modifiers {
            Modifiers::NONE
        }
        fn right_alt_down(&self) -> bool {
            false
        }
        fn now(&self) -> Instant {
            Instant::now()
        }
        fn animations(&self) -> bool {
            true
        }
        fn preview(
            &self,
            on: isize,
            source: isize,
            area: tt_core::switcher::RectF,
            scale: f32,
            opacity: u8,
        ) -> Option<Box<dyn PreviewHandle>> {
            let t0 = Instant::now();
            let inner = self.live.preview(on, source, area, scale, opacity)?;
            self.update_us.borrow_mut().push(t0.elapsed().as_micros());
            Some(Box::new(TimedHandle {
                inner,
                update_us: Rc::clone(&self.update_us),
            }))
        }
        fn supports_tabs(&self, _process: &str, _class: &str) -> bool {
            false
        }
        fn read_tabs(
            &self,
            _window: isize,
            _token: CancelToken,
            _on_done: Box<dyn FnOnce(ReadTabs) + Send>,
        ) -> StartRead {
            StartRead::NotPossible
        }
        fn select_tab(&self, _window: isize, _token: TabToken) {}
    }

    fn hwnd_of(window: &slint::Window) -> Option<isize> {
        window
            .with_winit_window(|native| match native.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => Some(h.hwnd.get()),
                _ => None,
            })
            .flatten()
    }

    fn stroke_named(key: NamedKey) -> Stroke {
        use slint::winit_030::winit::keyboard::{Key, KeyCode, PhysicalKey};
        Stroke {
            pressed: true,
            repeat: false,
            synthetic: false,
            key: Key::Named(key),
            physical: PhysicalKey::Code(KeyCode::F24),
        }
    }

    /// Matches a BGRA pixel from `tt_core::capture::Picture::bgra()` against an RGB target.
    fn match_colour_bgra(pixel: &[u8], target: [u8; 3]) -> bool {
        let db = i32::from(pixel[0]) - i32::from(target[2]);
        let dg = i32::from(pixel[1]) - i32::from(target[1]);
        let dr = i32::from(pixel[2]) - i32::from(target[0]);
        dr.abs() + dg.abs() + db.abs() <= 96
    }

    let mut builder = EventLoop::<slint::winit_030::SlintEvent>::with_user_event();
    builder.with_any_thread(true);
    slint::BackendSelector::new()
        .with_winit_event_loop_builder(builder)
        .select()
        .expect("winit backend");

    let sources: Vec<ColourSourceWindow> = COLOURS
        .iter()
        .enumerate()
        .map(|(i, &[r, g, b])| {
            let win = ColourSourceWindow::new().expect("source window");
            win.set_fill(Color::from_rgb_u8(r, g, b));
            win.window()
                .set_position(PhysicalPosition::new(16 + (i as i32) * 32, 16));
            win.show().expect("show source window");
            win
        })
        .collect();

    let update_us = Rc::new(RefCell::new(Vec::<u128>::new()));
    let system = Rc::new(MeasuredLive {
        live: Live,
        snapshot: RefCell::new(Snapshot::default()),
        update_us: Rc::clone(&update_us),
    });
    let switcher = Rc::new(Switcher::with(Rc::new(DesktopHost), system.clone()));

    let done_flag = Arc::new(AtomicBool::new(false));
    let timed_out = Arc::new(AtomicBool::new(false));
    let watchdog_done = Arc::clone(&done_flag);
    let watchdog_timeout = Arc::clone(&timed_out);
    let watchdog = std::thread::spawn(move || {
        let deadline = Instant::now() + OVERALL_LIMIT;
        while Instant::now() < deadline {
            if watchdog_done.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if !watchdog_done.load(Ordering::Relaxed) {
            watchdog_timeout.store(true, Ordering::Relaxed);
            let _ = slint::invoke_from_event_loop(|| {
                let _ = slint::quit_event_loop();
            });
        }
    });

    // 10 column changes: right neighbours, left neighbours, first-to-last, retargets.
    let plan: Vec<(u64, NamedKey)> = vec![
        (400, NamedKey::ArrowRight),  // 1
        (720, NamedKey::ArrowRight),  // 2
        (1040, NamedKey::ArrowRight), // 3
        (1360, NamedKey::ArrowLeft),  // 4
        (1680, NamedKey::ArrowLeft),  // 5
        (2000, NamedKey::ArrowLeft),  // 6 (wraps to last)
        (2340, NamedKey::ArrowRight), // 7 (wraps to first)
        (2680, NamedKey::ArrowRight), // 8
        (2740, NamedKey::ArrowRight), // 9 (60 ms retarget!)
        (3120, NamedKey::ArrowLeft),  // 10
    ];
    let worst_outside = Rc::new(Cell::new(0i32));
    let frames_sampled = Rc::new(Cell::new(0usize));

    let sources_async: Vec<ColourSourceWindow> = sources.iter().map(|s| s.clone_strong()).collect();
    let system_async = Rc::clone(&system);
    let switcher_async = Rc::clone(&switcher);
    let worst_async = Rc::clone(&worst_outside);
    let sampled_async = Rc::clone(&frames_sampled);
    let timer_holder: Rc<RefCell<Option<slint::Timer>>> = Rc::new(RefCell::new(None));
    let timer_holder_async = Rc::clone(&timer_holder);

    slint::spawn_local(async move {
        let mut raw_windows = Vec::with_capacity(sources_async.len());
        for (i, src) in sources_async.iter().enumerate() {
            let _ = src.window().winit_window().await;
            if let Some(hwnd) = hwnd_of(src.window()) {
                raw_windows.push(RawWindow {
                    window: hwnd,
                    pid: std::process::id() + i as u32 + 1,
                    title: format!("Window {} - {}", i + 1, APP_NAMES[i]),
                    visible: true,
                    on_screen: true,
                    monitor: 1,
                    exe: Some(PathBuf::from(format!(r"C:\Fixture\{}.exe", APP_NAMES[i]))),
                    description: Some(APP_NAMES[i].into()),
                    ..RawWindow::default()
                });
            }
        }
        let fg = raw_windows.first().map_or(0, |w| w.window);
        *system_async.snapshot.borrow_mut() = Snapshot {
            foreground: fg,
            windows: raw_windows,
        };
        let chord: tt_core::Hotkey = "Alt+`".parse().expect("hotkey");
        switcher_async.press(Open::Pinned, chord, Instant::now());

        let started = Instant::now();
        let next_action = Rc::new(Cell::new(0usize));
        let timer = slint::Timer::default();
        let sw_tick = Rc::clone(&switcher_async);
        let worst_tick = Rc::clone(&worst_async);
        let sampled_tick = Rc::clone(&sampled_async);
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(16),
            move || {
                let elapsed_ms = started.elapsed().as_millis() as u64;
                let idx = next_action.get();
                if idx < plan.len() && elapsed_ms >= plan[idx].0 {
                    if let Some(opening) = sw_tick.0.current() {
                        let key = stroke_named(plan[idx].1);
                        sw_tick.0.guard(|inner| {
                            let _ = inner.key(&opening, &key);
                        });
                    }
                    next_action.set(idx + 1);
                }
                if let Some(opening) = sw_tick.0.current()
                    && let Some(popup_hwnd) = opening.handle.get()
                    && let Ok(popup_rect) = tt_win::window_style::window_rect(popup_hwnd)
                {
                    let data = opening.ui.global::<SwitcherData<'_>>();
                    let scale = opening.ui.window().scale_factor();
                    // the middle of the preview band, where every picture is centred
                    let mid_y_logical = data.get_body_y()
                        + data.get_cols_preview_top()
                        + data.get_cols_preview_height() * 0.5;
                    let scan_y = popup_rect.y + (mid_y_logical * scale).round() as i32;
                    let line_rect = tt_core::capture::Rect {
                        origin: tt_core::capture::Point {
                            x: popup_rect.x,
                            y: scan_y,
                        },
                        width: popup_rect.width.max(1) as u32,
                        height: 1,
                    };
                    if let Ok(pic) = tt_win::grab::region(line_rect) {
                        sampled_tick.set(sampled_tick.get() + 1);
                        let bgra = pic.bgra();
                        let cols = data.get_columns();
                        let mut frame_max_out = 0i32;
                        for (c_idx, col) in cols.iter().enumerate() {
                            if !col.shown || c_idx >= COLOURS.len() {
                                continue;
                            }
                            let col_l = (col.x * scale).round() as i32;
                            let col_r = ((col.x + col.width) * scale).round() as i32;
                            let mut pic_l: Option<i32> = None;
                            let mut pic_r: Option<i32> = None;
                            for x in 0..pic.width() as usize {
                                let px = &bgra[x * 4..x * 4 + 4];
                                if match_colour_bgra(px, COLOURS[c_idx]) {
                                    let xi = x as i32;
                                    pic_l = Some(pic_l.map_or(xi, |v| v.min(xi)));
                                    pic_r = Some(pic_r.map_or(xi, |v| v.max(xi)));
                                }
                            }
                            if let (Some(pl), Some(pr)) = (pic_l, pic_r) {
                                let out_l = (col_l - pl).max(0);
                                let out_r = (pr - col_r).max(0);
                                let out = out_l.max(out_r);
                                frame_max_out = frame_max_out.max(out);
                                if out > worst_tick.get() {
                                    worst_tick.set(out);
                                }
                            }
                        }
                        println!("t={elapsed_ms:>4}ms | max_outside_px={frame_max_out}");
                    }
                }
                if elapsed_ms >= 3600 {
                    let _ = slint::quit_event_loop();
                }
            },
        );
        *timer_holder_async.borrow_mut() = Some(timer);
    })
    .expect("spawn measurement task");

    slint::run_event_loop_until_quit().expect("event loop");

    done_flag.store(true, Ordering::Relaxed);
    if let Some(t) = timer_holder.borrow_mut().take() {
        t.stop();
    }
    switcher.close();
    for src in &sources {
        let _ = src.hide();
    }
    let _ = watchdog.join();

    let mut samples = update_us.borrow().clone();
    samples.sort_unstable();
    let med = samples.get(samples.len() / 2).copied().unwrap_or(0);
    let p95 = samples
        .get((samples.len() * 95) / 100)
        .copied()
        .unwrap_or(0);
    let worst_u = samples.last().copied().unwrap_or(0);
    println!(
        "summary: frames={} worst_outside_px={} dwm_updates={} median={}us p95={}us max={}us",
        frames_sampled.get(),
        worst_outside.get(),
        samples.len(),
        med,
        p95,
        worst_u,
    );
    assert!(
        !timed_out.load(Ordering::Relaxed),
        "measure_columns_zoom_on_desktop hit the 30 s limit"
    );
}
