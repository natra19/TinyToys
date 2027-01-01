//! The window through the real software renderer, into a buffer instead of a screen.
//! `TT_SHOTS=<folder>` also writes the pictures as `window-*.png`. All data is made up.

use std::rc::Rc;
use std::time::Duration;

use i_slint_backend_testing::mock_elapsed_time;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Key, Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{LogicalPosition, PhysicalSize, Rgb8Pixel};
use tt_core::perf::{CoreClasses, PerfSample, Priority, ProcessDetails, Unavailable};
use tt_core::settings::PerformanceTab;
use tt_core::{Appearance, HighContrast, Rgb};

use super::fake::*;
use crate::engine::Event;

macro_rules! renders {
    ($($test:ident => $states:ident($theme:literal);)*) => {
        $(#[test]
        fn $test() {
            $states($theme);
        })*
    };
}

mod header;
mod history;
mod system;
mod tools;

struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

struct Screen {
    screen: Rc<MinimalSoftwareWindow>,
    rig: Rig,
    theme: &'static str,
}

impl Screen {
    fn new(theme: &'static str, tab: PerformanceTab) -> Self {
        Self::with(theme, tab, None)
    }

    fn with_classes(theme: &'static str, classes: CoreClasses) -> Self {
        Self::with(theme, PerformanceTab::Performance, Some(classes))
    }

    fn with(theme: &'static str, tab: PerformanceTab, classes: Option<CoreClasses>) -> Self {
        let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(screen.clone()))).expect("a new thread");
        screen.set_size(PhysicalSize::new(960, 640));
        let appearance = match theme {
            "contrast" => Appearance {
                high_contrast: Some(HighContrast {
                    background: Rgb(0, 0, 0),
                    text: Rgb(255, 255, 255),
                    highlight: Rgb(26, 235, 255),
                    highlight_text: Rgb(55, 0, 110),
                    disabled: Rgb(63, 242, 63),
                }),
                ..appearance(true)
            },
            name => appearance(name == "dark"),
        };
        let rig = Rig::open(Options {
            tab,
            appearance,
            core_classes: classes,
            ..Options::default()
        });
        let screen = Self { screen, rig, theme };
        screen.settle();
        screen
    }

    fn frame(&self, buffer: &mut [Rgb8Pixel], width: usize) {
        // the clock the other steps of the test use, so that it never goes back and every
        // fade and slide is over in the picture
        mock_elapsed_time(Duration::from_millis(100));
        self.screen.request_redraw();
        self.screen.draw_if_needed(|renderer| {
            renderer.render(buffer, width);
        });
    }

    fn settle(&self) {
        let size = self.screen.size();
        let mut buffer = vec![Rgb8Pixel::default(); (size.width * size.height) as usize];
        for _ in 0..6 {
            self.frame(&mut buffer, size.width as usize);
        }
    }

    fn draw(&self, name: &str, width: u32, height: u32, scale: f32) {
        self.screen.dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        });
        let (width, height) = (
            (width as f32 * scale) as u32,
            (height as f32 * scale) as u32,
        );
        self.screen.set_size(PhysicalSize::new(width, height));
        self.settle();
        let mut buffer = vec![Rgb8Pixel::default(); (width * height) as usize];
        for _ in 0..3 {
            self.frame(&mut buffer, width as usize);
        }
        save(name, self.theme, &buffer, width, height);
    }

    /// A wide size, the least and the default.
    fn both(&self, name: &str) {
        self.draw(&format!("{name}-wide"), 1600, 900, 1.0);
        self.draw(&format!("{name}-min"), 720, 480, 1.0);
        self.draw(name, 960, 640, 1.0);
    }

    fn key(&self, modifiers: &[Key], key: impl Into<slint::SharedString>) {
        self.rig.press(modifiers, key);
        self.settle();
    }

    fn click(&self, id: &str) {
        self.rig.click(id);
        self.settle();
    }

    fn event(&self, event: Event) {
        self.rig.event(event);
        self.settle();
    }

    fn samples(&self, count: u64) {
        for step in 1..=count {
            self.rig.devices(devices(step));
        }
        self.settle();
    }
}

fn save(name: &str, theme: &str, buffer: &[Rgb8Pixel], width: u32, height: u32) {
    let Some(folder) = std::env::var_os("TT_SHOTS") else {
        return;
    };
    let prefix = if name.starts_with("system") {
        ""
    } else {
        "window-"
    };
    let path = std::path::Path::new(&folder).join(format!("{prefix}{name}-{theme}.png"));
    let file = std::fs::File::create(path).expect("file");
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let bytes: Vec<u8> = buffer.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    let mut writer = encoder.write_header().expect("header");
    writer.write_image_data(&bytes).expect("pixels");
}

fn many() -> Vec<Made> {
    let mut all = processes();
    let extra = [
        (11856, "guard.exe", "Sample Antivirus Service", 316, 2.2),
        (12004, "editor.exe", "Sample Code Editor", 1400, 3.1),
        (12010, "editor.exe", "Sample Code Editor", 400, 0.3),
        (13000, "chat.exe", "Sample Chat", 606, 1.9),
        (14000, "music.exe", "Sample Music Player", 416, 0.9),
        (15000, "explorer.exe", "Sample File Manager", 186, 0.6),
        (16000, "sync.exe", "Sample Cloud Sync", 110, 0.2),
        (17000, "search.exe", "Sample Search", 160, 0.1),
        (18000, "helper.exe", "Sample Helper", 60, 0.1),
    ];
    for (pid, name, description, memory, cpu) in extra {
        all.push(Made {
            pid,
            name,
            description,
            memory,
            cpu,
            window: name == "editor.exe",
            lock: Lock::Open,
        });
    }
    all
}

fn fill(screen: &Screen) {
    let made = many();
    screen.rig.processes(list(&made, 1));
    screen.rig.processes(list(&made, 2));
    screen.settle();
}

fn details() -> ProcessDetails {
    ProcessDetails {
        command_line: Ok(r#""C:\Program Files\Sample\sample.exe" --project demo --verbose"#.into()),
        priority: Ok(Priority::Normal),
        efficiency_mode: Ok(false),
    }
}

fn processes_states(theme: &'static str) {
    let screen = Screen::new(theme, PerformanceTab::Processes);
    screen.both("processes-loading");
    fill(&screen);
    screen.key(&[], Key::DownArrow);
    screen.key(&[], Key::DownArrow);
    screen.both("processes");
    screen.draw("processes-150", 960, 640, 1.5);
    screen.draw("processes", 960, 640, 1.0);
    screen.key(&[], Key::Home);
    screen.key(&[], Key::RightArrow);
    screen.both("processes-group");
    screen.key(&[], Key::LeftArrow);
    screen.click("proc-row-4128");
    screen.key(&[Key::Shift], Key::F10);
    screen.both("menu");
    screen.event(Event::Details(identity(4128), Ok(details())));
    screen.click("menu-priority");
    screen.both("submenu");
    screen.key(&[], Key::Escape);
    screen.key(&[], Key::Escape);
    screen.key(&[], Key::Return);
    screen.event(Event::Details(identity(4128), Ok(details())));
    screen.both("details");
    screen.draw("details-150", 960, 640, 1.5);
    screen.draw("details", 960, 640, 1.0);
    screen.key(&[], Key::Escape);
}

fn dialog_states(theme: &'static str) {
    let screen = Screen::new(theme, PerformanceTab::Processes);
    fill(&screen);
    screen.click("proc-row-4128");
    screen.key(&[], Key::Delete);
    let id = screen
        .rig
        .calls()
        .into_iter()
        .find_map(|c| match c {
            Call::Prepare(id, _) => Some(id),
            _ => None,
        })
        .expect("prepared");
    screen.event(Event::EndReady(
        id,
        vec![(identity(4128), "Sample 3D application".into())],
    ));
    screen.both("dialog-end");
    screen.key(&[], Key::Escape);
    screen.click("proc-row-1188");
    screen.key(&[], Key::Delete);
    screen.both("dialog-no-rights");
    screen.key(&[], Key::Escape);
    screen.click("proc-row-4");
    screen.key(&[], Key::Delete);
    screen.both("dialog-critical");
    screen.key(&[], Key::Escape);
    screen.event(Event::Copied(true));
    screen.event(Event::Sample(PerfSample {
        at: screen.rig.tick(),
        processes: Some(Err(Unavailable::Failed)),
        totals: None,
        devices: Vec::new(),
        connections: None,
    }));
    screen.key(&[Key::Control], "p");
    screen.both("stale-paused");
}

fn performance_states(theme: &'static str) {
    let screen = Screen::new(theme, PerformanceTab::Performance);
    screen.both("perf-loading");
    screen.rig.devices(devices(1));
    screen.both("perf-first");
    screen.samples(55);
    screen.both("perf-cpu");
    screen.draw("perf-cpu-150", 960, 640, 1.5);
    screen.draw("perf-cpu", 960, 640, 1.0);
    let graph = screen.rig.element("perf-graph-cpu");
    let (at, size) = (graph.absolute_position(), graph.size());
    let position = LogicalPosition::new(at.x + size.width * 0.7, at.y + size.height / 2.0);
    screen
        .screen
        .dispatch_event(WindowEvent::PointerMoved { position });
    screen.settle();
    screen.draw("perf-readout", 960, 640, 1.0);
    screen.screen.dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
    screen.screen.dispatch_event(WindowEvent::PointerExited);
    screen.click("perf-per-core");
    screen.both("perf-cores");
    for step in 56..80 {
        let mut all = devices(step);
        all[0] = cpu(step, 32);
        screen.rig.devices(all);
    }
    screen.settle();
    screen.both("perf-32-cores");
    screen.click("perf-total");
    let names = ["memory", "disk-0", "network-7", "gpu-1", "battery"];
    for name in names {
        screen.click(&format!("perf-device-{name}"));
        screen.samples(58);
        screen.both(&format!("perf-{name}"));
    }
    screen.click("perf-device-gpu-1");
    let mut asleep = devices(60);
    asleep[4] = gpu(60, true);
    screen.rig.devices(asleep);
    screen.settle();
    screen.both("perf-asleep");
}

fn unavailable_states(theme: &'static str) {
    let screen = Screen::new(theme, PerformanceTab::Performance);
    let mut first = devices(1);
    if let tt_core::perf::DeviceData::Cpu(cpu) = &mut first[0].data {
        cpu.power_watts = Err(Unavailable::NoPowerMeter);
        cpu.temperature = Err(Unavailable::Failed);
        cpu.clock_mhz = Err(Unavailable::NotReported);
    }
    screen.rig.devices(first);
    screen.settle();
    screen.both("perf-unavailable");
}

renders! {
    processes_light => processes_states("light");
    processes_dark => processes_states("dark");
    processes_contrast => processes_states("contrast");
    dialogs_light => dialog_states("light");
    dialogs_dark => dialog_states("dark");
    performance_light => performance_states("light");
    performance_dark => performance_states("dark");
    performance_contrast => performance_states("contrast");
    unavailable_light => unavailable_states("light");
    unavailable_dark => unavailable_states("dark");
}
