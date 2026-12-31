//! Writes the session and the layout into the window.

mod columns;
mod columns_frame;
mod folded;
mod grid;
mod open;
mod render;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use tt_core::settings::SwitcherLayout;
use tt_core::switcher::text::item_name;
use tt_core::switcher::{
    ColumnMotion, ColumnPose, ColumnTarget, Frame, Kind, Layout, Mode, RectF, Scroll, Session,
    TAB_INDENT_COL, TAB_ROW_HEIGHT, View as Shown, Window, WindowTabs, matching_tabs,
};
use tt_ui::pictures::{Bitmap, SHADOW_PADDING};
use tt_win::process::Icon;

use crate::preview::{ColumnWish, Wish};
use crate::system::{IconSizes, SizedIcon};
use crate::ui::{
    ColumnView, FoldAppView, GroupView, ItemView, SwitcherData, SwitcherWindow, TabMoreView,
    TabView,
};

/// Live thumbnail targets returned by [`View::render`].
pub(crate) enum RenderWishes {
    SingleOrGrid(Vec<Wish>),
    Columns(Vec<ColumnWish>),
}

/// Rows shown with a digit.
const DIGITS: usize = 9;

#[derive(Clone)]
struct SlotPicture {
    icon: Image,
    shadow: Image,
}

struct Pictures {
    row: SlotPicture,
    caption: SlotPicture,
    preview: SlotPicture,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HitKind {
    Window(isize),
    Tab { window: isize, tab: usize },
}

#[derive(Clone, Copy)]
struct HitTarget {
    kind: HitKind,
    rect: RectF,
}

fn format_more(above: usize, below: usize) -> slint::SharedString {
    match (above, below) {
        (0, 0) => Default::default(),
        (0, b) => format!("+{b} more").into(),
        (a, 0) => format!("\u{2191} {a} more").into(),
        (a, b) => format!("\u{2191} {a} \u{b7} \u{2193} {b} more").into(),
    }
}

pub(crate) struct View {
    frame: Frame,
    motion: bool,
    epoch: Instant,
    scroll: Scroll,
    /// App index (into `WindowList::apps`) currently opened wide in `Columns` mode.
    open_app: Option<usize>,
    /// Last selected window per app index in `Columns` mode, so each slim column shows its
    /// app's most recent / last-selected window and the open column keeps its own window
    /// during the 80 ms hover dwell on another column.
    app_preview_window: HashMap<usize, isize>,
    /// Single-clock column + preview zoom motion engine (`Columns` mode).
    column_motion: ColumnMotion,
    /// Eligible preview window (`Some(id)` or `None` if minimized/off-screen) per visible
    /// column `app_idx`, used on every frame tick of `column_motion`.
    col_preview_targets: HashMap<usize, Option<isize>>,
    /// The window each visible column stands for, whether it has a picture or not.
    col_windows: HashMap<usize, isize>,
    /// Owning `app_idx` of each visible `items` row in `Columns` mode.
    col_item_owner: Vec<Option<usize>>,
    /// Owning `app_idx` of visible `tabs` / `tab_mores` in `Columns` mode.
    col_tab_owner: Option<usize>,
    /// Apps currently backed by a live DWM thumbnail in `Columns` mode.
    col_live_apps: HashSet<usize>,
    /// Previously selected app index in `Columns` mode (so the per-column marker slides
    /// vertically within one column and fades cleanly when moving to another column).
    prev_sel_app: Option<usize>,
    /// Last arranged `first_row` of the wide column in `Columns` mode.
    wide_first_row: usize,
    /// Last arranged `(first_column, top_count, bottom_count)` in `Columns` mode.
    column_bands: (usize, usize, usize),
    /// App indices (into `WindowList::apps`) currently unfolded in `List` / `Compact`.
    unfolded_apps: Vec<usize>,
    /// True during hover-unfold in `List`/`Compact` so `scroll.first` never shifts the hovered line.
    pin_scroll: bool,
    /// The last selection change came from the pointer: nothing scrolls or folds back.
    pointer_driven: bool,
    /// The windows whose tabs are open. Keys leave the selected one; the pointer only adds
    /// to them, so that nothing above it moves.
    open_tabs: Vec<isize>,
    /// The window of each item of the `items` model.
    ids: Vec<isize>,
    /// `(window_id, tab_index)` for each item of the `tabs` model.
    tab_ids: Vec<(isize, usize)>,
    /// Tabs that have already completed their initial glide-in entrance.
    entered_tabs: HashSet<(isize, usize)>,
    /// Most recent window of each app in `fold_apps` model (for `app-clicked`).
    app_windows: Vec<Option<isize>>,
    /// Visible hit targets in logical window coordinates (for pointer hover selection).
    hits: Vec<HitTarget>,
    columns: Rc<VecModel<ColumnView>>,
    fold_apps: Rc<VecModel<FoldAppView>>,
    groups: Rc<VecModel<GroupView>>,
    items: Rc<VecModel<ItemView>>,
    tabs: Rc<VecModel<TabView>>,
    tab_mores: Rc<VecModel<TabMoreView>>,
    /// By app identity.
    icons: HashMap<String, Pictures>,
}

/// The session's state while it is being written out.
struct Picture<'a> {
    session: &'a Session,
    shown: Shown,
    flat: Vec<isize>,
    layout: Layout,
}

fn image(icon: &Icon) -> Image {
    let pixels =
        SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&icon.rgba, icon.width, icon.height);
    Image::from_rgba8(pixels)
}

/// Changes only the rows that differ, so that their elements stay and animate cleanly.
fn sync<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    if model.row_count() != rows.len() {
        model.set_vec(rows);
        return;
    }
    for (index, row) in rows.into_iter().enumerate() {
        if model.row_data(index).as_ref() != Some(&row) {
            model.set_row_data(index, row);
        }
    }
}

fn slot(sized: &SizedIcon) -> SlotPicture {
    SlotPicture {
        icon: image(&sized.icon),
        shadow: sized.shadow.as_ref().map(Bitmap::image).unwrap_or_default(),
    }
}

fn pad_logical(side_px: u32, scale: f32) -> f32 {
    let pad_px = (SHADOW_PADDING * (side_px as f32 / 40.0)).round();
    pad_px / scale
}

impl View {
    pub(crate) fn new(
        ui: &SwitcherWindow,
        frame: Frame,
        scale: f32,
        sizes: IconSizes,
        motion: bool,
        now: Instant,
    ) -> Self {
        let columns = Rc::new(VecModel::default());
        let fold_apps = Rc::new(VecModel::default());
        let groups = Rc::new(VecModel::default());
        let items = Rc::new(VecModel::default());
        let tabs = Rc::new(VecModel::default());
        let tab_mores = Rc::new(VecModel::default());
        let body = frame.body();
        let data = ui.global::<SwitcherData<'_>>();
        data.set_scale(scale);
        data.set_row_icon_size(sizes.row as f32 / scale);
        data.set_row_shadow_pad(pad_logical(sizes.row, scale));
        data.set_caption_icon_size(sizes.caption as f32 / scale);
        data.set_caption_shadow_pad(pad_logical(sizes.caption, scale));
        data.set_preview_icon_size(sizes.preview as f32 / scale);
        data.set_preview_shadow_pad(pad_logical(sizes.preview, scale));
        data.set_width(frame.width);
        data.set_height(frame.height);
        data.set_layout_mode(match frame.mode {
            SwitcherLayout::List => 0,
            SwitcherLayout::Thumbnails => 1,
            SwitcherLayout::Compact => 2,
            SwitcherLayout::Columns => 3,
        });
        if let Some(g) = frame.grid {
            data.set_card_height(g.card_height);
            data.set_card_slot_pad(g.slot_pad);
            data.set_card_slot_width(g.slot_width);
            data.set_card_slot_height(g.slot_height);
        }
        if let Some(c) = frame.columns {
            data.set_cols_rows_top(c.rows_top);
            data.set_cols_preview_top(c.preview_top);
            data.set_cols_preview_height(c.preview_height);
            data.set_row_height(c.row_height);
        } else {
            data.set_row_height(frame.pitch - 2.0);
            data.set_child_row_height((frame.pitch - 4.0).max(28.0) - 2.0);
        }
        data.set_tab_row_height(TAB_ROW_HEIGHT);
        data.set_single(frame.kind == Kind::Single);
        data.set_dense(frame.dense);
        data.set_body_y(body.y);
        data.set_body_height(body.height);
        data.set_columns(ModelRc::from(columns.clone()));
        data.set_fold_apps(ModelRc::from(fold_apps.clone()));
        data.set_groups(ModelRc::from(groups.clone()));
        data.set_items(ModelRc::from(items.clone()));
        data.set_tabs(ModelRc::from(tabs.clone()));
        data.set_tab_mores(ModelRc::from(tab_mores.clone()));
        Self {
            frame,
            motion,
            epoch: now,
            scroll: Scroll::default(),
            open_app: None,
            app_preview_window: HashMap::new(),
            column_motion: ColumnMotion::new(),
            col_preview_targets: HashMap::new(),
            col_windows: HashMap::new(),
            col_item_owner: Vec::new(),
            col_tab_owner: None,
            col_live_apps: HashSet::new(),
            prev_sel_app: None,
            wide_first_row: 0,
            column_bands: (0, 0, 0),
            unfolded_apps: Vec::new(),
            pin_scroll: false,
            pointer_driven: false,
            open_tabs: Vec::new(),
            ids: Vec::new(),
            tab_ids: Vec::new(),
            entered_tabs: HashSet::new(),
            app_windows: Vec::new(),
            hits: Vec::new(),
            columns,
            fold_apps,
            groups,
            items,
            tabs,
            tab_mores,
            icons: HashMap::new(),
        }
    }

    pub(crate) fn layout_mode(&self) -> SwitcherLayout {
        self.frame.mode
    }

    pub(crate) fn open_app(&self) -> Option<usize> {
        self.open_app
    }

    pub(crate) fn set_open_app(&mut self, app: Option<usize>) {
        self.open_app = app;
    }

    pub(crate) fn wide_first_row(&self) -> usize {
        self.wide_first_row
    }

    pub(crate) fn column_bands(&self) -> (usize, usize, usize) {
        self.column_bands
    }

    pub(crate) fn now_ms(&self, now: Instant) -> f64 {
        now.saturating_duration_since(self.epoch).as_secs_f64() * 1000.0
    }

    pub(crate) fn columns_motion_active(&self, now: Instant) -> bool {
        self.frame.mode == SwitcherLayout::Columns && self.column_motion.is_active(self.now_ms(now))
    }

    pub(crate) fn add_icon(
        &mut self,
        identity: String,
        row: &SizedIcon,
        caption: &SizedIcon,
        preview: &SizedIcon,
    ) {
        let pictures = Pictures {
            row: slot(row),
            caption: slot(caption),
            preview: slot(preview),
        };
        self.icons.insert(identity, pictures);
    }

    /// The window behind item `index` of the `items` model.
    pub(crate) fn id(&self, index: i32) -> Option<isize> {
        self.ids.get(usize::try_from(index).ok()?).copied()
    }

    /// `(window, tab_index)` behind `index` of the `tabs` model.
    pub(crate) fn tab_at(&self, index: i32) -> Option<(isize, usize)> {
        self.tab_ids.get(usize::try_from(index).ok()?).copied()
    }

    /// The window pictured in the column of app `index`, minimized ones included.
    pub(crate) fn column_window(&self, index: i32) -> Option<isize> {
        let app = usize::try_from(index).ok()?;
        self.col_windows.get(&app).copied()
    }

    /// The most recent window of app `index` of the `fold_apps` model.
    pub(crate) fn app_window(&self, index: i32) -> Option<isize> {
        self.app_windows
            .get(usize::try_from(index).ok()?)
            .copied()
            .flatten()
    }

    /// The listed window or tab under logical client coordinate `(x, y)`, if any.
    pub(crate) fn hit(&self, x: f32, y: f32) -> Option<HitKind> {
        self.hit_rect_at(x, y).map(|(kind, _)| kind)
    }

    /// The hit target and its exact rectangle under logical client coordinate `(x, y)`.
    pub(crate) fn hit_rect_at(&self, x: f32, y: f32) -> Option<(HitKind, RectF)> {
        self.hits.iter().find_map(|target| {
            let r = target.rect;
            let inside = x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
            inside.then_some((target.kind, r))
        })
    }

    /// True if any currently rendered tab row is awaiting its `entered = true` reveal flip.
    pub(crate) fn has_unentered_tabs(&self) -> bool {
        (0..self.tabs.row_count()).any(|i| {
            self.tabs
                .row_data(i)
                .is_some_and(|row| row.shown && !row.entered)
        })
    }

    /// Flips newly inserted tab rows from `entered = false` to `entered = true` so they
    /// glide and fade in smoothly over 130 ms ease-out.
    pub(crate) fn reveal_pending_tabs(&mut self) {
        for index in 0..self.tabs.row_count() {
            if let Some(mut row) = self.tabs.row_data(index)
                && !row.entered
            {
                row.entered = true;
                self.tabs.set_row_data(index, row);
                if let Some(&key) = self.tab_ids.get(index) {
                    self.entered_tabs.insert(key);
                }
            }
        }
    }

    fn render_header(&self, ui: &SwitcherWindow, session: &Session) {
        let data = ui.global::<SwitcherData<'_>>();
        data.set_searching(session.mode() == Mode::Search);
        data.set_hint(session.hint().into());
        data.set_message(session.message().unwrap_or_default().into());
        if data.get_query().as_str() != session.query() {
            data.set_query(session.query().into());
            if session.mode() == Mode::Search {
                ui.invoke_focus_search();
            }
        }
        let (title, help) = session.empty_block().unwrap_or_default();
        data.set_empty_title(title.into());
        data.set_empty_help(help.into());
    }

    fn item(&self, identity: &str, app: &str, window: &Window, for_caption: bool) -> ItemView {
        let icon_set = self.icons.get(identity);
        let pictures = icon_set.map(|p| if for_caption { &p.caption } else { &p.row });
        let thumb_pic = icon_set.map(|p| &p.preview);
        ItemView {
            title: window.label.as_str().into(),
            full_title: window.title.as_str().into(),
            name: item_name(window, app).into(),
            minimized: window.minimized,
            warning: window.elevated || window.hung,
            has_icon: pictures.is_some(),
            icon: pictures.map(|p| p.icon.clone()).unwrap_or_default(),
            shadow: pictures.map(|p| p.shadow.clone()).unwrap_or_default(),
            thumb_icon: thumb_pic.map(|p| p.icon.clone()).unwrap_or_default(),
            thumb_shadow: thumb_pic.map(|p| p.shadow.clone()).unwrap_or_default(),
            ..ItemView::default()
        }
    }
}
