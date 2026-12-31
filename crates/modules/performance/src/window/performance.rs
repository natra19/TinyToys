//! The Performance tab: the listed devices, their histories and the pictures of their graphs.
//! The histories belong to the window and go with it.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Model, SharedString, VecModel};
use tt_core::perf::{CoreClass, CoreClasses, DeviceData, DeviceId, DeviceSample, Unavailable};

use super::content::tiles::TileText;
use super::content::{self, GraphSpec, Series};
use super::figures;
use crate::devices::{neighbour, reconcile};
use crate::history::{History, SPAN};
use crate::ui::{GraphData, PerfData, PerfWindow, RailItem, RailKey, Tile};

mod drawing;

/// Slot numbers of `graph-sized`: main graphs from 0, the second row from 10, cores from 100.
const SECOND: i32 = 10;
const CORES: i32 = 100;
const SPARKS: i32 = -1;
const FIGURES: i32 = -2;

#[derive(Default)]
struct Models {
    devices: Rc<VecModel<RailItem>>,
    mains: Rc<VecModel<GraphData>>,
    seconds: Rc<VecModel<GraphData>>,
    cores: Rc<VecModel<GraphData>>,
    tiles: Rc<VecModel<Tile>>,
}

pub(crate) struct Performance {
    pub(crate) selected: DeviceId,
    pub(crate) per_core: bool,
    devices: Vec<DeviceSample>,
    histories: HashMap<(DeviceId, Series), History>,
    interval: Duration,
    /// The time of the newest sample: a paused view stays where it was.
    now: Option<Instant>,
    /// The selection changed and no sample with its details came yet.
    pending: bool,
    sizes: HashMap<i32, (u32, u32)>,
    /// The slot and age of the point being read.
    readout: Option<(i32, Duration)>,
    models: Models,
    /// The P- and E-cores, on a processor that has both.
    pub(crate) classes: Option<CoreClasses>,
}

pub(crate) fn sync<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    let wanted = rows.len();
    for (at, row) in rows.into_iter().enumerate() {
        match model.row_data(at) {
            Some(old) if old == row => {}
            Some(_) => model.set_row_data(at, row),
            None => model.push(row),
        }
    }
    while model.row_count() > wanted {
        model.remove(model.row_count() - 1);
    }
}

impl Performance {
    pub(crate) fn new(interval: Duration) -> Self {
        Self {
            selected: DeviceId::Cpu,
            per_core: false,
            devices: Vec::new(),
            histories: HashMap::new(),
            interval,
            now: None,
            pending: false,
            sizes: HashMap::new(),
            readout: None,
            models: Models::default(),
            classes: None,
        }
    }

    pub(crate) fn connect(&self, ui: &PerfWindow) {
        let data = ui.global::<PerfData<'_>>();
        data.set_devices(self.models.devices.clone().into());
        data.set_mains(self.models.mains.clone().into());
        data.set_seconds(self.models.seconds.clone().into());
        data.set_cores(self.models.cores.clone().into());
        data.set_tiles(self.models.tiles.clone().into());
    }

    pub(crate) fn set_interval(&mut self, interval: Duration) {
        self.interval = interval;
        self.histories
            .values_mut()
            .for_each(|h| h.set_interval(interval));
    }

    /// After a pause: the next sample starts new runs.
    pub(crate) fn interrupt(&mut self) {
        self.histories.values_mut().for_each(History::interrupt);
    }

    /// The row of the selected device, and the number of rows.
    pub(crate) fn position(&self) -> (Option<usize>, usize) {
        let row = self.devices.iter().position(|d| d.id == self.selected);
        (row, self.devices.len())
    }

    fn listed(&self) -> Vec<DeviceId> {
        self.devices.iter().map(|d| d.id).collect()
    }

    /// Takes the devices of one sample. Returns whether the selection had to move.
    pub(crate) fn take(&mut self, at: Instant, devices: Vec<DeviceSample>) -> bool {
        if devices.is_empty() {
            return false;
        }
        for device in &devices {
            for (series, value) in content::values(device) {
                let interval = self.interval;
                self.histories
                    .entry((device.id, series))
                    .or_insert_with(|| History::new(interval))
                    .push(at, value.ok());
            }
        }
        self.devices = devices;
        let listed = self.listed();
        self.histories.retain(|(id, _), _| listed.contains(id));
        self.now = Some(at);
        self.pending = false;
        let selected = reconcile(self.selected, &listed);
        let moved = selected != self.selected;
        if moved {
            self.choose(selected);
        }
        moved
    }

    fn choose(&mut self, id: DeviceId) {
        self.selected = id;
        self.readout = None;
        self.pending = true;
    }

    /// A click on a rail entry. Returns whether the selection changed.
    pub(crate) fn select(&mut self, row: i32) -> bool {
        let id = usize::try_from(row)
            .ok()
            .and_then(|row| self.devices.get(row))
            .map(|d| d.id);
        match id {
            Some(id) if id != self.selected => {
                self.choose(id);
                true
            }
            _ => false,
        }
    }

    pub(crate) fn key(&mut self, key: RailKey) -> bool {
        let listed = self.listed();
        let id = match key {
            RailKey::Up => neighbour(self.selected, &listed, -1),
            RailKey::Down => neighbour(self.selected, &listed, 1),
            RailKey::Home => listed.first().copied().unwrap_or(self.selected),
            RailKey::End => listed.last().copied().unwrap_or(self.selected),
        };
        let changed = id != self.selected;
        if changed {
            self.choose(id);
        }
        changed
    }

    /// Returns whether the size is new.
    pub(crate) fn sized(&mut self, slot: i32, width: i32, height: i32) -> bool {
        let size = (
            u32::try_from(width).unwrap_or(0),
            u32::try_from(height).unwrap_or(0),
        );
        self.sizes.insert(slot, size) != Some(size)
    }

    fn history(&self, series: Series) -> Option<&History> {
        self.histories.get(&(self.selected, series))
    }

    fn selected_device(&self) -> Option<&DeviceSample> {
        self.devices.iter().find(|d| d.id == self.selected)
    }

    fn cores(&self, device: &DeviceSample) -> Option<usize> {
        match &device.data {
            DeviceData::Cpu(cpu) => cpu.per_core.as_ref().ok().map(Vec::len),
            _ => None,
        }
    }

    fn cores_figure(&self, device: &DeviceSample) -> Option<TileText> {
        let classes = self.classes.as_ref()?;
        matches!(device.data, DeviceData::Cpu(_)).then(|| TileText {
            id: "cores",
            name: "Cores",
            value: format!(
                "{} P-cores, {} E-cores",
                classes.performance_cores, classes.efficiency_cores
            ),
            note: String::new(),
            missing: false,
        })
    }

    /// The class of the logical processor at `core` of `count`. The samples carry no ids, so
    /// none is named when the two lists differ in length.
    pub(super) fn core_class(&self, core: usize, count: usize) -> Option<CoreClass> {
        let processors = &self.classes.as_ref()?.processors;
        (processors.len() == count).then(|| processors[core].class)
    }

    fn series_at(&self, slot: i32) -> Option<Series> {
        let specs = content::graphs(self.selected_device()?);
        let (mains, seconds): (Vec<_>, Vec<_>) = specs.into_iter().partition(|spec| spec.main);
        let (list, at) = if slot >= SECOND {
            (seconds, slot - SECOND)
        } else {
            (mains, slot)
        };
        usize::try_from(at)
            .ok()
            .and_then(|at| list.get(at))
            .map(|s| s.series)
    }

    /// The pointer is at `fraction` of the width of the graph.
    pub(crate) fn hover(&mut self, slot: i32, fraction: f32) {
        let age = SPAN.mul_f64(f64::from(1.0 - fraction.clamp(0.0, 1.0)));
        self.readout = Some((slot, age));
    }

    pub(crate) fn leave(&mut self, slot: i32) {
        if self.readout.is_some_and(|(read, _)| read == slot) {
            self.readout = None;
        }
    }

    /// Left (-1) reads the point before, Right (1) the one after.
    pub(crate) fn step(&mut self, slot: i32, delta: i32) {
        let points = self
            .series_at(slot)
            .and_then(|series| Some(self.history(series)?.runs(self.now?)));
        let mut ages: Vec<Duration> = points
            .into_iter()
            .flatten()
            .flatten()
            .map(|p| p.age)
            .collect();
        // oldest first
        ages.sort_by(|a, b| b.cmp(a));
        if ages.is_empty() {
            return;
        }
        let at = self
            .readout
            .filter(|(read, _)| *read == slot)
            .and_then(|(_, age)| (0..ages.len()).min_by_key(|&i| ages[i].abs_diff(age)));
        let next = match at {
            Some(at) => (at as i64 + i64::from(delta)).clamp(0, ages.len() as i64 - 1) as usize,
            None => ages.len() - 1,
        };
        self.readout = Some((slot, ages[next]));
    }

    pub(crate) fn render(&self, ui: &PerfWindow) {
        let data = ui.global::<PerfData<'_>>();
        sync(&self.models.devices, self.rail(ui));
        let row = self.devices.iter().position(|d| d.id == self.selected);
        data.set_selected(row.map_or(-1, |r| r as i32));
        data.set_per_core(self.per_core);
        let device = self.selected_device();
        let asleep = device.is_some_and(content::asleep);
        // nothing is read while paused, so nothing is on its way
        let paused = data.get_paused();
        let message = match device {
            None if paused => "Paused".into(),
            None => "Loading...".into(),
            Some(_) if asleep => Unavailable::Asleep.message().into(),
            Some(_) => SharedString::new(),
        };
        data.set_message(message);
        data.set_title(device.map_or("", |d| d.name.as_str()).into());
        data.set_kind(device.map_or(-1, |d| content::kind(d.id)));
        data.set_asleep(asleep);
        data.set_subtitle(device.map(content::subtitle).unwrap_or_default().into());
        data.set_can_split(device.is_some_and(|d| matches!(d.data, DeviceData::Cpu(_))));
        let shown = device.filter(|_| !asleep);
        self.render_graphs(ui, shown);
        let value = shown.map(content::rail_value).unwrap_or_default();
        let (focal, unit) = value.split_once(' ').unwrap_or(("", ""));
        data.set_focal(focal.into());
        data.set_focal_unit(unit.into());
        self.render_figures(&data, shown, paused);
    }

    fn render_figures(&self, data: &PerfData<'_>, shown: Option<&DeviceSample>, paused: bool) {
        let mut tiles = shown
            .map(|d| content::tiles(d, self.pending))
            .unwrap_or_default();
        for tile in &mut tiles {
            if paused && tile.value == content::tiles::LOADING {
                tile.value = "Paused".to_owned();
            }
        }
        if let Some(figure) = shown.and_then(|d| self.cores_figure(d)) {
            tiles.insert(tiles.len().min(1), figure);
        }
        let thermal = tiles.iter().any(|t| t.note == content::THERMAL_NOTE);
        data.set_thermal_note(if thermal { content::THERMAL_NOTE } else { "" }.into());
        let columns = self.sizes.get(&FIGURES).map_or(6, |&(columns, _)| columns);
        let (places, height) = figures::place(&tiles, columns);
        data.set_tiles_height(height);
        let tiles = tiles.into_iter().zip(places).map(|(t, place)| Tile {
            id: format!("perf-value-{}", t.id).into(),
            name: t.name.into(),
            value: t.value.into(),
            note: t.note.into(),
            missing: t.missing,
            column: place.column,
            span: place.span,
            top: place.top,
        });
        sync(&self.models.tiles, tiles.collect());
    }

    fn render_graphs(&self, ui: &PerfWindow, device: Option<&DeviceSample>) {
        let Some(device) = device else {
            sync(&self.models.mains, Vec::new());
            sync(&self.models.seconds, Vec::new());
            sync(&self.models.cores, Vec::new());
            return;
        };
        let split = self.per_core && self.cores(device).is_some_and(|n| n > 0);
        let (mains, seconds): (Vec<_>, Vec<_>) = content::graphs(device)
            .into_iter()
            .partition(|spec| spec.main);
        let mains = if split { Vec::new() } else { mains };
        let drawn = |specs: Vec<GraphSpec>, from: i32| {
            (from..)
                .zip(specs)
                .map(|(slot, spec)| self.graph(ui, device, slot, spec))
                .collect::<Vec<_>>()
        };
        sync(&self.models.mains, drawn(mains, 0));
        // the per core view has no room for the smaller graphs
        let seconds = if split { Vec::new() } else { seconds };
        sync(&self.models.seconds, drawn(seconds, SECOND));
        sync(&self.models.cores, self.core_graphs(ui, device, split));
    }
}
