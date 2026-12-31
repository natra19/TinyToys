//! The pictures and texts of the graphs and the rail.

use slint::{ComponentHandle, Image, Model, Rgb8Pixel, SharedString};
use tt_core::perf::{CoreClass, DeviceData, DeviceId, DeviceSample, Reading, Unavailable};

use super::content::{self, Axis, GraphSpec, Series};
use super::{CORES, Performance, SECOND, SPARKS};
use crate::format::{bit_rate_axis, byte_rate_axis, bytes, celsius, graph_point, percent};
use crate::graph::{self, Palette, Plot, Run};
use crate::history::{SPAN, axis_max};
use crate::ui::{GraphData, Hue, PerfWindow, RailItem};

/// Logical pixels free at the right of a main graph: for the word at the middle of a percentage
/// axis, or only for the dot.
const PERCENT_ROOM: i32 = 32;
const DOT_ROOM: i32 = 6;

/// How a graph is drawn.
#[derive(Clone, Copy)]
struct Look {
    scale: f32,
    grid: bool,
    thin: bool,
    reserve: i32,
    dot: Option<Rgb8Pixel>,
}

fn pixel(color: slint::Color) -> Rgb8Pixel {
    Rgb8Pixel {
        r: color.red(),
        g: color.green(),
        b: color.blue(),
    }
}

fn hue(ui: &PerfWindow, id: DeviceId) -> Hue {
    let kind = usize::try_from(content::kind(id)).unwrap_or(0);
    ui.get_hues().row_data(kind).unwrap_or_default()
}

impl Performance {
    /// The top of the axis of `series` on the device `id`, and its label.
    pub(super) fn top(&self, id: DeviceId, series: Series, axis: Axis) -> (f64, String) {
        let highest = |series: Series| {
            let stats = self.histories.get(&(id, series));
            stats
                .and_then(|h| h.stats(self.now?))
                .map_or(0.0, |s| s.highest)
        };
        match axis {
            Axis::Percent => (100.0, percent(100.0)),
            Axis::Total(Some(total)) if total > 0 => (total as f64, bytes(total)),
            Axis::Total(_) => {
                let (top, label) = byte_rate_axis(highest(series));
                (top, label.trim_end_matches("/s").to_owned())
            }
            Axis::DiskRate => byte_rate_axis(highest(Series::Read).max(highest(Series::Write))),
            Axis::NetworkRate => {
                let both = highest(Series::Receive).max(highest(Series::Send));
                let shared = if series == Series::Traffic {
                    highest(Series::Traffic)
                } else {
                    both
                };
                bit_rate_axis(shared)
            }
            Axis::Watts => {
                let top = axis_max(highest(series));
                (top, format!("{top:.0} W"))
            }
            Axis::Degrees => {
                let top = if highest(series) > 100.0 {
                    150.0
                } else {
                    100.0
                };
                (top, celsius(top as f32))
            }
        }
    }

    fn runs(&self, id: DeviceId, series: Series, top: f64) -> Vec<Run> {
        let (Some(history), Some(now)) = (self.histories.get(&(id, series)), self.now) else {
            return Vec::new();
        };
        let span = SPAN.as_secs_f64();
        history
            .runs(now)
            .into_iter()
            .map(|run| {
                run.into_iter()
                    .map(|point| {
                        let x = 1.0 - point.age.as_secs_f64() / span;
                        (x as f32, (point.value / top) as f32)
                    })
                    .collect()
            })
            .collect()
    }

    fn picture(&self, slot: i32, runs: &[Run], palette: Palette, look: Look) -> Image {
        let (width, height) = self.sizes.get(&slot).copied().unwrap_or_default();
        let plot = Plot {
            runs,
            width,
            height,
            scale: look.scale,
            grid: look.grid,
            thin: look.thin,
            right: look.reserve as f32 * look.scale,
            dot: look.dot,
        };
        graph::draw(plot, palette)
            .map(Image::from_rgb8)
            .unwrap_or_default()
    }

    /// A sparkline with nothing behind it, so that the block's hover colour shows through.
    fn spark(&self, runs: &[Run], palette: Palette, scale: f32) -> Image {
        let (width, height) = self.sizes.get(&SPARKS).copied().unwrap_or_default();
        let plot = Plot {
            runs,
            width,
            height,
            scale,
            grid: false,
            thin: true,
            right: 0.0,
            dot: None,
        };
        graph::draw(plot, palette)
            .map(|drawn| Image::from_rgba8(graph::cut_out(&drawn, palette.background)))
            .unwrap_or_default()
    }

    /// The point read on a graph: its text and place, if there is one.
    fn point(&self, slot: i32, series: Series, top: f64, look: Look) -> Option<(String, f32, f32)> {
        let (read, age) = self.readout?;
        if read != slot {
            return None;
        }
        let point = self.history(series)?.at_age(self.now?, age)?;
        let height = self.sizes.get(&slot)?.1.max(1) as f32;
        let edge = graph::edge(look.scale, look.dot.is_some());
        let y = (point.value / top).clamp(0.0, 1.0) as f32;
        let x = 1.0 - (point.age.as_secs_f64() / SPAN.as_secs_f64()) as f32;
        let text = graph_point(point.age, &series.text(point.value));
        Some((text, x, (edge + (1.0 - y) * (height - 2.0 * edge)) / height))
    }

    /// Why there is no line, or nothing.
    fn state(&self, series: Series, current: Option<Reading<f64>>) -> String {
        let drawn = self
            .history(series)
            .and_then(|h| h.stats(self.now?))
            .is_some();
        if drawn {
            return String::new();
        }
        match current {
            Some(Err(Unavailable::NotMeasuredYet | Unavailable::NotReported)) if self.pending => {
                "Collecting...".to_owned()
            }
            Some(Err(Unavailable::NotMeasuredYet)) | Some(Ok(_)) | None => {
                "Collecting...".to_owned()
            }
            Some(Err(reason)) => reason.message(),
        }
    }

    fn stats_text(&self, series: Series) -> Option<String> {
        let stats = self.history(series)?.stats(self.now?)?;
        let current = stats
            .current
            .map_or_else(|| "not available".to_owned(), |v| series.text(v));
        Some(format!(
            "Current {current}, lowest {}, average {}, highest {}",
            series.text(stats.lowest),
            series.text(stats.average),
            series.text(stats.highest)
        ))
    }

    pub(super) fn graph(
        &self,
        ui: &PerfWindow,
        device: &DeviceSample,
        slot: i32,
        spec: GraphSpec,
    ) -> GraphData {
        let scale = ui.window().scale_factor();
        let hue = hue(ui, device.id);
        // the smaller graphs stand on a card of their own, the others on the device's card
        let outside = (SECOND..CORES).contains(&slot);
        let core = matches!(spec.series, Series::Core(_));
        let palette = Palette {
            background: pixel(if outside { ui.get_card() } else { hue.block }),
            area: pixel(if outside || core { hue.soft } else { hue.area }),
            grid: pixel(ui.get_grid()),
            line: pixel(hue.line),
        };
        let (top, label) = self.top(device.id, spec.series, spec.axis);
        let current = content::values(device)
            .into_iter()
            .find(|(s, _)| *s == spec.series)
            .map(|(_, v)| v);
        let state = self.state(spec.series, current);
        let runs = self.runs(device.id, spec.series, top);
        let main = !outside && !core;
        let percentage = main && matches!(spec.axis, Axis::Percent) && state.is_empty();
        let look = Look {
            scale,
            // no gridlines through the text that stands for the line
            grid: state.is_empty(),
            thin: core,
            reserve: match (percentage, main) {
                (true, _) => PERCENT_ROOM,
                (false, true) => DOT_ROOM,
                (false, false) => 0,
            },
            dot: main.then(|| pixel(ui.get_dot_ring())),
        };
        let point = self.point(slot, spec.series, top, look);
        let (readout, x, y) = point.unwrap_or_default();
        let value = self
            .stats_text(spec.series)
            .unwrap_or_else(|| state.clone());
        let suffix = match spec.series {
            Series::Core(core) => format!("cpu-core-{core}"),
            _ if slot == 0 => content::device_id(device.id),
            _ => format!("{}-{slot}", content::device_id(device.id)),
        };
        let title = match spec.series {
            Series::Core(core) => format!("CPU {core}"),
            _ => spec.title.to_owned(),
        };
        let class = match (spec.series, &device.data) {
            (Series::Core(core), DeviceData::Cpu(cpu)) => {
                let count = cpu.per_core.as_ref().map_or(0, Vec::len);
                self.core_class(usize::from(core), count)
            }
            _ => None,
        };
        let (class_name, class_short) = match class {
            Some(CoreClass::Performance) => ("P-core", "P"),
            Some(CoreClass::Efficiency) => ("E-core", "E"),
            None => ("", ""),
        };
        GraphData {
            class_name: class_name.into(),
            class_short: class_short.into(),
            id: format!("perf-graph-{suffix}").into(),
            title: title.into(),
            top: match current {
                // a core says its value, the others how high their axis goes
                Some(Ok(now)) if core => spec.series.text(now).into(),
                // an axis without a line measures nothing
                _ if core || !state.is_empty() => SharedString::new(),
                _ => label.into(),
            },
            picture: self.picture(slot, &runs, palette, look),
            reserve: look.reserve,
            half: if percentage { "50%" } else { "" }.into(),
            note: if spec.series == Series::Temperature && spec.title == "Thermal zone" {
                content::THERMAL_NOTE.into()
            } else {
                SharedString::new()
            },
            state: state.into(),
            value: value.into(),
            readout: readout.into(),
            marker_x: x,
            marker_y: y,
        }
    }

    pub(super) fn rail(&self, ui: &PerfWindow) -> Vec<RailItem> {
        let scale = ui.window().scale_factor();
        self.devices
            .iter()
            .map(|device| {
                let hue = hue(ui, device.id);
                let background = if device.id == self.selected {
                    hue.selected
                } else {
                    ui.get_card()
                };
                let palette = Palette {
                    background: pixel(background),
                    area: pixel(hue.soft),
                    grid: pixel(background),
                    line: pixel(hue.line),
                };
                let (series, axis) = content::summary(device);
                let (top, _) = self.top(device.id, series, axis);
                let runs = if content::asleep(device) {
                    Vec::new()
                } else {
                    self.runs(device.id, series, top)
                };
                let value = content::rail_value(device);
                RailItem {
                    id: format!("perf-device-{}", content::device_id(device.id)).into(),
                    kind: content::kind(device.id),
                    name: device.name.as_str().into(),
                    spark: self.spark(&runs, palette, scale),
                    label: format!("{}, {value}", device.name).into(),
                    value: value.into(),
                }
            })
            .collect()
    }

    pub(super) fn core_graphs(
        &self,
        ui: &PerfWindow,
        device: &DeviceSample,
        split: bool,
    ) -> Vec<GraphData> {
        let count = if split {
            self.cores(device).unwrap_or(0)
        } else {
            0
        };
        (0..count)
            .map(|core| {
                let spec = GraphSpec {
                    series: Series::Core(core as u16),
                    title: "",
                    axis: Axis::Percent,
                    main: true,
                };
                self.graph(ui, device, CORES + core as i32, spec)
            })
            .collect()
    }
}
