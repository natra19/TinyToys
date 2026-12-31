//! Draws the plots when the range, the data, the size or the theme changed, and writes the
//! pointed moment.

use std::rc::Rc;

use slint::{Color, ComponentHandle, Image, Model, Rgb8Pixel, SharedString, VecModel};

mod lane;

use self::lane::{glyph, lane};
use super::super::Inner;
use super::super::performance::sync;
use super::moment::Moment;
use super::state::State;
use super::text::{self, Zone};
use crate::format::{bit_rate_axis, bytes, percent};
use crate::graph::timeline::{self, Shape, Style, Trace};
use crate::record::view_model::range::TimeRange;
use crate::record::view_model::{Column, Level, Series};
use crate::ui::{HistBusy, HistData, HistPart, HistRow, HistView, Hue, PerfWindow};

const NAMES: [&str; 5] = ["CPU", "Memory", "Disk", "Network", "GPU"];
const NOT_POINTED: &str = "Point at a chart to see what was busy.";
const NOTHING_THEN: &str = "Nothing was recorded at this time.";
const MIB: u64 = 1024 * 1024;

/// What the pictures were drawn from.
#[derive(Clone, PartialEq)]
struct Key {
    generation: u64,
    range: TimeRange,
    size: (u32, u32),
    scale: f32,
    colors: Vec<Color>,
}

/// The pictures and the models. They live as long as the window.
#[derive(Default)]
pub(super) struct Drawn {
    rows: Rc<VecModel<HistRow>>,
    axis: Rc<VecModel<SharedString>>,
    dots: Rc<VecModel<f32>>,
    busy: Rc<VecModel<HistBusy>>,
    /// Of a plot, in physical pixels.
    size: (u32, u32),
    key: Option<Key>,
    columns: Vec<Column>,
    /// The top of each row's axis, in the unit of its series.
    tops: [f64; 5],
}

impl Drawn {
    pub(super) fn connect(&self, data: &HistData<'_>) {
        data.set_rows(self.rows.clone().into());
        data.set_axis(self.axis.clone().into());
        data.set_dots(self.dots.clone().into());
        data.set_busy(self.busy.clone().into());
    }

    /// Returns whether the size is new.
    pub(super) fn sized(&mut self, size: (u32, u32)) -> bool {
        std::mem::replace(&mut self.size, size) != size
    }

    pub(super) fn width(&self) -> u32 {
        self.size.0
    }

    pub(super) fn columns(&self) -> &[Column] {
        &self.columns
    }

    /// Frees the pictures and the columns.
    pub(super) fn clear(&mut self) {
        self.key = None;
        self.columns = Vec::new();
        sync(&self.rows, Vec::new());
        sync(&self.axis, Vec::new());
        sync(&self.dots, Vec::new());
        sync(&self.busy, Vec::new());
    }
}

fn pixel(color: Color) -> Rgb8Pixel {
    Rgb8Pixel {
        r: color.red(),
        g: color.green(),
        b: color.blue(),
    }
}

/// The series of the area and line of each row.
const SERIES: [Series; 5] = [
    Series::Cpu,
    Series::Memory,
    Series::DiskActive,
    Series::Receive,
    Series::Gpu,
];

fn fractions(
    columns: &[Column],
    series: Series,
    top: f64,
    of: fn(Level) -> f64,
) -> Vec<Option<f32>> {
    columns
        .iter()
        .map(|c| c.level(series).map(|level| (of(level) / top) as f32))
        .collect()
}

/// The top of each row's axis and its label.
fn axes(columns: &[Column]) -> [(f64, String); 5] {
    let highest = |series: Series| {
        columns
            .iter()
            .filter_map(|c| c.level(series))
            .fold(0.0_f64, |most, level| most.max(level.highest))
    };
    let whole = || (100.0, percent(100.0));
    let memory = columns.iter().filter_map(|c| c.memory_total_mb).max();
    let memory = memory.map_or_else(
        || (1.0, String::new()),
        |mb| (f64::from(mb.max(1)), bytes(u64::from(mb) * MIB)),
    );
    let network = highest(Series::Receive).max(highest(Series::Send));
    let (bits, label) = bit_rate_axis(network * 8.0);
    [whole(), memory, whole(), (bits / 8.0, label), whole()]
}

/// What the moment panel says.
#[derive(Default)]
struct Said {
    title: String,
    range: String,
    message: &'static str,
    lines: Vec<Vec<text::Part>>,
    narrow: Vec<Vec<text::Part>>,
    high_cpu: bool,
    high_memory: bool,
    busy: Vec<text::Busy>,
    /// The record whose processes are still to be read.
    missing: Option<i64>,
    value: String,
    /// By row, a fraction of the plot height; negative for none.
    dots: Vec<f32>,
}

fn said(state: &State, drawn: &Drawn, moment: &Moment, scale: f32, zone: Zone<'_>) -> Said {
    let pointed = state.cursor_column().zip(state.cursor);
    let column = pointed.and_then(|(at, cursor)| Some((drawn.columns.get(at as usize)?, cursor)));
    let Some((column, cursor)) = column else {
        return Said {
            message: NOT_POINTED,
            value: NOT_POINTED.to_owned(),
            ..Said::default()
        };
    };
    let records = state.data.as_ref().map(|d| d.loaded.timeline.records());
    let Some(record) = column.peak.and_then(|at| records?.get(at)) else {
        let title = text::moment_time(cursor.time_ms, zone);
        return Said {
            value: format!("{title}, {NOTHING_THEN}"),
            title,
            message: NOTHING_THEN,
            ..Said::default()
        };
    };
    let processes = record.processes().or_else(|| moment.held(record.time_ms));
    let totals = record.totals();
    let title = text::moment_time(record.time_ms, zone);
    let range = match column.span_ms {
        Some((from, to)) if column.records > 1 => text::peak_range(from, to, zone),
        _ => String::new(),
    };
    let height = drawn.size.1.max(1);
    let dots = SERIES
        .iter()
        .zip(drawn.tops)
        .map(|(&series, top)| {
            column.level(series).map_or(-1.0, |level| {
                let fraction = (level.highest / top) as f32;
                timeline::level_y(fraction, height, scale) / height as f32
            })
        })
        .collect();
    Said {
        value: text::spoken(&title, &totals, column.marks),
        title,
        range,
        message: "",
        lines: text::totals_lines(&totals, false),
        narrow: text::totals_lines(&totals, true),
        high_cpu: column.marks.high_cpu,
        high_memory: column.marks.high_memory,
        busy: processes.map(text::busiest).unwrap_or_default(),
        missing: processes.is_none().then_some(record.time_ms),
        dots,
    }
}

fn parts(lines: Vec<Vec<text::Part>>) -> slint::ModelRc<slint::ModelRc<HistPart>> {
    let line = |parts: Vec<text::Part>| {
        let parts: Vec<HistPart> = parts
            .into_iter()
            .map(|p| HistPart {
                label: p.label.into(),
                value: p.value.into(),
            })
            .collect();
        slint::ModelRc::new(VecModel::from(parts))
    };
    let lines: Vec<_> = lines.into_iter().map(line).collect();
    slint::ModelRc::new(VecModel::from(lines))
}

#[derive(Clone, Copy)]
struct Paint {
    size: (u32, u32),
    scale: f32,
    surface: Rgb8Pixel,
    ground: Rgb8Pixel,
    ink: Rgb8Pixel,
}

/// The five plots with their names and scales.
fn rows(columns: &[Column], axes: &[(f64, String); 5], hues: &[Hue], paint: Paint) -> Vec<HistRow> {
    let (width, height) = paint.size;
    let row = |at: usize| {
        let (series, top) = (SERIES[at], axes[at].0);
        let average = fractions(columns, series, top, |l| l.average);
        let highest = fractions(columns, series, top, |l| l.highest);
        let send = (series == Series::Receive)
            .then(|| fractions(columns, Series::Send, top, |l| l.highest));
        let trace = Trace {
            average: &average,
            highest: &highest,
            dashed: send.as_deref(),
        };
        let style = Style {
            background: paint.surface,
            ground: paint.ground,
            around: paint.surface,
            area: pixel(hues[at].area),
            line: pixel(hues[at].line),
            ink: paint.ink,
        };
        let picture = timeline::plot(&trace, width, height, paint.scale, style)
            .map(Image::from_rgb8)
            .unwrap_or_default();
        HistRow {
            name: NAMES[at].into(),
            scale: axes[at].1.as_str().into(),
            picture,
        }
    };
    (0..5).map(row).collect()
}

/// The pictures, if what they are drawn from changed.
fn draw(ui: &PerfWindow, state: &State, drawn: &mut Drawn, zone: Zone<'_>) {
    let Some(data) = state.data.as_ref() else {
        return;
    };
    let history = ui.global::<HistData<'_>>();
    let scale = ui.window().scale_factor();
    let hues: Vec<Hue> = (0..5)
        .map(|at| ui.get_hues().row_data(at).unwrap_or_default())
        .collect();
    let surface = ui.get_card();
    let (ground, ink) = (ui.get_plot_ground(), history.get_ink());
    let mut colors = vec![surface, ground, ink];
    colors.extend(hues.iter().flat_map(|h| [h.area, h.line]));
    let key = Key {
        generation: data.generation,
        range: state.range,
        size: drawn.size,
        scale,
        colors,
    };
    if drawn.key.as_ref() == Some(&key) {
        return;
    }
    let width = drawn.size.0;
    drawn.columns = data.loaded.timeline.columns(state.range, width);
    let columns = &drawn.columns;
    let axes = axes(columns);
    let paint = Paint {
        size: drawn.size,
        scale,
        surface: pixel(surface),
        ground: pixel(ground),
        ink: pixel(ink),
    };
    sync(&drawn.rows, rows(columns, &axes, &hues, paint));
    let labels = (0..5).map(|at| {
        let time = state.range.time_at(f64::from(at) / 4.0);
        SharedString::from(text::axis_label(time, state.range.len_ms(), zone))
    });
    sync(&drawn.axis, labels.collect());
    history.set_lane(lane(columns, scale, pixel(ink)));
    history.set_triangle(glyph(Shape::Triangle, scale, pixel(ink)));
    history.set_diamond(glyph(Shape::Diamond, scale, pixel(ink)));
    history.set_empty(width > 0 && columns.iter().all(|c| c.records == 0));
    drawn.tops = axes.map(|(top, _)| top);
    drawn.key = Some(key);
}

/// The words of the moment panel.
fn write(data: &HistData<'_>, drawn: &Drawn, said: Said) {
    data.set_value(said.value.into());
    data.set_moment_title(said.title.into());
    data.set_moment_range(said.range.into());
    data.set_moment_message(said.message.into());
    data.set_lines(parts(said.lines));
    data.set_narrow_lines(parts(said.narrow));
    data.set_high_cpu(said.high_cpu);
    data.set_high_memory(said.high_memory);
    data.set_busy_loading(said.missing.is_some());
    sync(&drawn.dots, said.dots);
    let busy = said.busy.into_iter().map(|b| HistBusy {
        name: b.name.into(),
        cpu: b.cpu.into(),
        memory: b.memory.into(),
        label: b.label.into(),
    });
    sync(&drawn.busy, busy.collect());
}

impl Inner {
    pub(crate) fn render_history(&self) {
        if !self.history_shown() {
            return;
        }
        let data = self.ui.global::<HistData<'_>>();
        let scale = self.ui.window().scale_factor();
        let mut window = self.state.borrow_mut();
        let history = &mut window.history;
        let archive = history.archive.clone();
        let recording = archive.as_ref().is_some_and(|a| a.recording());
        data.set_save_failed(archive.as_ref().is_some_and(|a| a.save_failed()));
        let zone = |time: i64| archive.as_ref().and_then(|a| a.local(time));
        let Some(state) = history.state.as_ref() else {
            return;
        };
        let oldest = state.data.as_ref().map(|d| d.loaded.oldest_day_ms);
        let view = match oldest {
            // without a source there is nothing to wait for
            None if archive.is_none() => HistView::Off,
            None => HistView::Loading,
            Some(None) if recording => HistView::First,
            Some(None) => HistView::Off,
            Some(Some(_)) => HistView::Records,
        };
        data.set_view(view);
        data.set_preset(state.preset().map_or(-1, |at| at as i32));
        data.set_off_note(view == HistView::Records && !recording);
        data.set_unreadable(state.data.as_ref().is_some_and(|d| d.loaded.unreadable));
        data.set_pinned(state.cursor.is_some_and(|c| c.pinned));
        if view != HistView::Records {
            history.drawn.key = None;
            history.drawn.columns.clear();
        } else {
            draw(&self.ui, state, &mut history.drawn, &zone);
        }
        let drawn = &history.drawn;
        let said = if view == HistView::Records {
            said(state, drawn, &history.moment, scale, &zone)
        } else {
            Said {
                message: NOT_POINTED,
                ..Said::default()
            }
        };
        let at = state.cursor_column().filter(|_| view == HistView::Records);
        data.set_cursor(at.is_some());
        let width = drawn.width().max(1) as f32;
        data.set_cursor_x(at.map_or(0.0, |at| (at as f32 + 0.5) / width));
        let missing = said.missing;
        write(&data, drawn, said);
        // the fake and the real source both answer later, never from inside the question
        if let Some((archive, time_ms)) = archive.as_ref().zip(missing)
            && let Some(request) = history.moment.ask(time_ms)
        {
            archive.moment(time_ms, request);
        }
    }
}
