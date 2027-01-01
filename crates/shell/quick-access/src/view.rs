//! Writes the state into the window. Rows are updated in place.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use tt_core::ModuleId;
use tt_core::quick_access::{Color, Target, ToolAction};
use tt_ui::pictures::SHADOW_PADDING;
use tt_win::shell_items::{IconImage, ShellTarget};

use crate::state::{LINE, Sel, State, Subject};
use crate::ui::{Hue, Icons, LetterData, MenuLine, Qa, QuickWindow, RailData, RowData, TileData};

mod lists;
mod overlays;
#[cfg(test)]
pub(crate) use overlays::ghost_place;
mod panels;
mod tiles;

/// Under the scrolled board, inside the popup; logical pixels.
const MARGIN: f32 = 6.0;

/// Logical icon sides: picker rows and window cards, the small icons of a folder's plate, and
/// the lines of a list.
pub(crate) const PICKER_ICON: f32 = 20.0;
pub(crate) const MINI_ICON: f32 = 18.0;
pub(crate) const ROW_ICON: f32 = 28.0;

/// Exact physical pixel side for a logical icon size at `scale`.
pub(crate) fn icon_px(logical: f32, scale: f32) -> u32 {
    (logical * scale).round().max(1.0) as u32
}

/// Physical shadow padding matching `tt_ui::pictures::contact_shadow` for `icon_px`.
pub(crate) fn shadow_pad_px(side_px: u32) -> u32 {
    (SHADOW_PADDING * (side_px as f32 / 40.0)).round() as u32
}

pub(crate) fn slint_image(image: &IconImage) -> Image {
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(image.width, image.height);
    let bytes = buffer.make_mut_bytes();
    let length = bytes.len().min(image.rgba.len());
    bytes[..length].copy_from_slice(&image.rgba[..length]);
    Image::from_rgba8(buffer)
}

/// A shell icon and the shadow under it.
#[derive(Clone)]
pub(crate) struct Picture {
    pub image: Image,
    pub shadow: Image,
}

impl Picture {
    fn byte_size(&self) -> usize {
        let img = self.image.size();
        let sh = self.shadow.size();
        (img.width as usize) * (img.height as usize) * 4
            + (sh.width as usize) * (sh.height as usize) * 4
    }
}

/// Maximum total RGBA bytes kept in the icon cache (~12 MiB) and maximum entry count.
const MAX_CACHE_BYTES: usize = 12 * 1024 * 1024;
const MAX_CACHE_ENTRIES: usize = 384;

/// Bounded FIFO cache of shell icons + contact shadows by `(target, physical_px)`.
#[derive(Default)]
pub(crate) struct Cache {
    entries: HashMap<(ShellTarget, u32), Picture>,
    order: VecDeque<(ShellTarget, u32)>,
    bytes: usize,
}

impl Cache {
    #[cfg(test)]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn get(&self, key: &(ShellTarget, u32)) -> Option<&Picture> {
        self.entries.get(key)
    }

    pub(crate) fn contains_key(&self, key: &(ShellTarget, u32)) -> bool {
        self.entries.contains_key(key)
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = &(ShellTarget, u32)> {
        self.entries.keys()
    }

    pub(crate) fn insert(&mut self, key: (ShellTarget, u32), value: Picture) {
        let add = value.byte_size();
        if let Some(old) = self.entries.insert(key.clone(), value) {
            self.bytes = self.bytes.saturating_sub(old.byte_size());
        } else {
            self.order.push_back(key);
        }
        self.bytes += add;
        self.evict_over_limit();
    }

    pub(crate) fn insert_if_absent(
        &mut self,
        key: (ShellTarget, u32),
        make: impl FnOnce() -> Picture,
    ) {
        if !self.entries.contains_key(&key) {
            self.insert(key, make());
        }
    }

    pub(crate) fn retain(
        &mut self,
        mut keep: impl FnMut(&(ShellTarget, u32), &mut Picture) -> bool,
    ) {
        let mut kept_bytes = 0usize;
        self.entries.retain(|k, v| {
            let stay = keep(k, v);
            if stay {
                kept_bytes += v.byte_size();
            }
            stay
        });
        self.order.retain(|k| self.entries.contains_key(k));
        self.bytes = kept_bytes;
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.bytes = 0;
    }

    #[cfg(test)]
    pub(crate) fn byte_size(&self) -> usize {
        self.bytes
    }

    fn evict_over_limit(&mut self) {
        while self.entries.len() > MAX_CACHE_ENTRIES || self.bytes > MAX_CACHE_BYTES {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(removed) = self.entries.remove(&oldest) {
                self.bytes = self.bytes.saturating_sub(removed.byte_size());
            }
        }
    }
}

/// What Rust reads and moves in the window.
pub(crate) trait Scrolls {
    fn name_text(&self) -> String;
    fn popup_width(&self) -> f32;
    fn scroll(&self) -> f32;
    fn set_scroll(&self, scroll: f32);
    fn folder_scroll(&self) -> f32;
    fn set_folder_scroll(&self, scroll: f32);
    fn set_list_scroll(&self, scroll: f32);
}

impl Scrolls for QuickWindow {
    fn name_text(&self) -> String {
        self.global::<Qa>().get_name_text().into()
    }

    fn popup_width(&self) -> f32 {
        self.global::<Qa>().get_width()
    }

    fn scroll(&self) -> f32 {
        self.global::<Qa>().get_scroll()
    }

    fn set_scroll(&self, scroll: f32) {
        self.global::<Qa>().set_scroll(scroll);
    }

    fn folder_scroll(&self) -> f32 {
        self.global::<Qa>().get_folder_scroll()
    }

    fn set_folder_scroll(&self, scroll: f32) {
        self.global::<Qa>().set_folder_scroll(scroll);
    }

    fn set_list_scroll(&self, scroll: f32) {
        self.global::<Qa>().set_list_scroll(scroll);
    }
}

pub(crate) struct View {
    tiles: Rc<VecModel<TileData>>,
    members: Rc<VecModel<TileData>>,
    rows: Rc<VecModel<RowData>>,
    letters: Rc<VecModel<LetterData>>,
    menu: Rc<VecModel<MenuLine>>,
    rail: Rc<VecModel<RailData>>,
    /// What is in the name box, so that typing is not overwritten.
    naming: RefCell<Option<Subject>>,
    /// The selection that was last brought into view.
    revealed: RefCell<Option<Sel>>,
}

/// Writes `rows` into the model without replacing the elements that stay.
fn set_rows<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    while model.row_count() > rows.len() {
        model.remove(model.row_count() - 1);
    }
    for (row, data) in rows.into_iter().enumerate() {
        match model.row_data(row) {
            Some(old) if old == data => {}
            Some(_) => model.set_row_data(row, data),
            None => model.push(data),
        }
    }
}

impl View {
    pub(crate) fn new(ui: &QuickWindow) -> Self {
        let view = Self {
            tiles: Rc::default(),
            members: Rc::default(),
            rows: Rc::default(),
            letters: Rc::default(),
            menu: Rc::default(),
            rail: Rc::default(),
            naming: RefCell::default(),
            revealed: RefCell::default(),
        };
        let qa = ui.global::<Qa>();
        qa.set_tiles(ModelRc::from(view.tiles.clone()));
        qa.set_members(ModelRc::from(view.members.clone()));
        qa.set_rows(ModelRc::from(view.rows.clone()));
        qa.set_letters(ModelRc::from(view.letters.clone()));
        qa.set_menu_lines(ModelRc::from(view.menu.clone()));
        qa.set_rail(ModelRc::from(view.rail.clone()));
        view
    }

    /// Clears per-opening tracking when reusing a warm window.
    pub(crate) fn reset(&self) {
        *self.naming.borrow_mut() = None;
        *self.revealed.borrow_mut() = None;
    }

    fn render_rail(&self, ui: &QuickWindow, state: &State) {
        let glyphs = ui.global::<Icons>();
        let entries = state.rail_entries().into_iter().enumerate();
        let rows: Vec<RailData> = entries
            .map(|(i, (action, name))| (i, action, name, state.rail_match(action, name)))
            .map(|(i, action, name, (filtering, found))| RailData {
                marked: found,
                dimmed: filtering && !found,
                id: format!("qa-rail-{}", action.id()).into(),
                name: name.into(),
                icon: action_icon(&glyphs, action),
                selected: state.rail == Some(i),
            })
            .collect();
        let qa = ui.global::<Qa>();
        qa.set_rail_shown(state.show_tools);
        qa.set_rail_selected(state.rail.is_some());
        set_rows(&self.rail, rows);
    }

    pub(crate) fn render(
        &self,
        ui: &QuickWindow,
        state: &State,
        icons: &Cache,
        scale: f32,
        writable: bool,
    ) {
        let qa = ui.global::<Qa>();
        let metrics = state.metrics();
        let side = icon_px(metrics.icon, scale);
        qa.set_scale(scale);
        qa.set_board_x(metrics.side);
        qa.set_board_y(state.board_y());
        qa.set_tile_icon(side as f32 / scale);
        qa.set_shadow_pad(shadow_pad_px(side) as f32 / scale);
        qa.set_tile_icon_y(metrics.icon_y);
        qa.set_tile_dash_y(metrics.dash_y);
        qa.set_tile_text_y(metrics.text_y);
        qa.set_hint(state.hint().into());
        self.render_tiles(ui, state, icons, scale);
        self.render_lists(ui, state, icons, scale);
        self.render_rail(ui, state);
        panels::render(ui, state, icons, scale, writable);
        self.render_overlays(ui, state, icons, scale);
        let selected = state.selected.clone();
        if *self.revealed.borrow() != selected && !state.dragging() {
            self.reveal(ui, state);
            *self.revealed.borrow_mut() = selected;
        }
    }

    /// Scrolls so that the selection is in view.
    fn reveal(&self, ui: &QuickWindow, state: &State) {
        let qa = ui.global::<Qa>();
        let Some(selected) = &state.selected else {
            return;
        };
        if state.listing() {
            let rows = state.rows();
            let Some(at) = rows
                .iter()
                .position(|row| row.sel().as_ref() == Some(selected))
            else {
                return;
            };
            // the heading above the first line of a group stays with it
            let top = at.saturating_sub(1) as f32 * LINE;
            let bottom = (at + 1) as f32 * LINE;
            let strip = if qa.get_letters().row_count() > 0 {
                40.0
            } else {
                0.0
            };
            let room = qa.get_height() - state.board_y() - MARGIN - strip;
            let now = -qa.get_list_scroll();
            if top < now {
                qa.set_list_scroll(-top);
            } else if bottom > now + room {
                qa.set_list_scroll(room - bottom);
            }
        } else if state.open.is_none() {
            let tiles = state.tiles();
            let found = tiles
                .tiles
                .iter()
                .find(|(slot, _)| Sel::Slot(*slot) == *selected);
            let Some((_, rect)) = found else {
                return;
            };
            let room = qa.get_height() - qa.get_board_y() - MARGIN;
            let mut top = -qa.get_scroll();
            if rect.y < top {
                top = rect.y;
            } else if rect.bottom() + 8.0 > top + room {
                top = rect.bottom() + 8.0 - room;
            }
            qa.set_scroll(-top.clamp(0.0, (tiles.height - room).max(0.0)));
        }
    }

    /// Where the selection is, for a menu asked by keyboard.
    pub(crate) fn selected_point(&self, ui: &QuickWindow) -> (f32, f32) {
        let qa = ui.global::<Qa>();
        let fallback = (qa.get_width() / 2.0, qa.get_height() / 2.0);
        if !qa.get_tiled() {
            let at = self.rows.iter().position(|row| row.selected);
            return at.map_or(fallback, |at| {
                let y = 125.0 + (at + 1) as f32 * LINE + qa.get_list_scroll();
                (qa.get_width() / 2.0, y)
            });
        }
        let folder = qa.get_folder();
        if folder.shown {
            let tile = self.members.iter().find(|tile| tile.selected);
            return tile.map_or(fallback, |tile| {
                (
                    folder.x + 12.0 + tile.x + tile.w,
                    folder.y + 54.0 + tile.y + tile.h / 2.0,
                )
            });
        }
        let tile = self.tiles.iter().find(|tile| tile.selected);
        tile.map_or(fallback, |tile| {
            let x = qa.get_board_x() + tile.x + tile.w - 20.0;
            (
                x,
                qa.get_board_y() + qa.get_scroll() + tile.y + tile.h / 2.0,
            )
        })
    }
}

fn small(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

fn hue(color: Color) -> Hue {
    match color {
        Color::Neutral => Hue::Neutral,
        Color::Blue => Hue::Blue,
        Color::Rose => Hue::Rose,
        Color::Green => Hue::Green,
        Color::Sand => Hue::Sand,
        Color::Lilac => Hue::Lilac,
        Color::Teal => Hue::Teal,
        Color::Olive => Hue::Olive,
        Color::Plum => Hue::Plum,
    }
}

/// The hue the tool has everywhere.
fn tool_hue(module: ModuleId) -> Hue {
    match module {
        ModuleId::AdvancedCopy => Hue::Blue,
        ModuleId::AlwaysOnTop => Hue::Rose,
        ModuleId::ColorPicker => Hue::Green,
        ModuleId::Awake => Hue::Sand,
        ModuleId::DeskNotes => Hue::Lilac,
        ModuleId::Converter => Hue::Teal,
        ModuleId::CompareFormat => Hue::Olive,
        ModuleId::Performance => Hue::Plum,
        // no Quick Access action opens these yet, and the popup has no hue for them
        ModuleId::ScreenCapture | ModuleId::HttpClient => Hue::Neutral,
    }
}

fn action_icon(glyphs: &Icons<'_>, action: ToolAction) -> Image {
    match action {
        ToolAction::PickColor => glyphs.get_eyedropper(),
        ToolAction::AwakeToggle => glyphs.get_drink_coffee(),
        ToolAction::NewNote => glyphs.get_note(),
        ToolAction::NewChecklist => glyphs.get_task_list_square_ltr(),
        ToolAction::NoteFromClipboard => glyphs.get_clipboard_paste(),
        ToolAction::ToggleNotes => glyphs.get_eye(),
        ToolAction::AllNotes => glyphs.get_apps_list(),
        ToolAction::OpenConverter => glyphs.get_arrow_swap(),
        ToolAction::OpenCompareFormat => glyphs.get_braces(),
        ToolAction::OpenPerformance => glyphs.get_pulse(),
        ToolAction::CaptureScreen => glyphs.get_camera(),
        ToolAction::CaptureActiveWindow => glyphs.get_window(),
        ToolAction::CaptureLastRegion => glyphs.get_arrow_counterclockwise(),
        ToolAction::OpenLibrary => glyphs.get_image_multiple(),
        ToolAction::OpenHttpClient => glyphs.get_globe(),
    }
}

/// Shown until the shell icon is there, and when there is none.
fn generic_icon(glyphs: &Icons<'_>, target: &Target) -> Image {
    match target {
        Target::Folder(_) => glyphs.get_folder_open(),
        Target::App(_) => glyphs.get_app_generic(),
        Target::File(_) | Target::Action(_) => glyphs.get_document(),
    }
}

/// The picture of an item at `side` pixels: `(image, shadow, ours)`.
fn picture(
    glyphs: &Icons<'_>,
    state: &State,
    target: &Target,
    icons: &Cache,
    side: u32,
) -> (Image, Image, bool) {
    if let Target::Action(action) = target {
        return (action_icon(glyphs, *action), Image::default(), true);
    }
    let shell = state.shell_target(target);
    match shell.and_then(|t| icons.get(&(t, side)).cloned()) {
        Some(found) => (found.image, found.shadow, false),
        None => (generic_icon(glyphs, target), Image::default(), true),
    }
}
