//! Writes the session and the layout into the window.

use std::collections::HashMap;
use std::rc::Rc;

use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use tt_core::switcher::text::item_name;
use tt_core::switcher::{Frame, Kind, Layout, Mode, RectF, Scroll, Session, View as Shown, Window};
use tt_ui::pictures::{Bitmap, SHADOW_PADDING};
use tt_win::process::Icon;

use crate::preview::Wish;
use crate::system::{IconSizes, SizedIcon};
use crate::ui::{GroupView, ItemView, SwitcherData, SwitcherWindow};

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

pub(crate) struct View {
    frame: Frame,
    scroll: Scroll,
    /// The window of each item of the model.
    ids: Vec<isize>,
    groups: Rc<VecModel<GroupView>>,
    items: Rc<VecModel<ItemView>>,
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

/// Changes only the rows that differ, so that their elements stay.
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
    pub(crate) fn new(ui: &SwitcherWindow, frame: Frame, scale: f32, sizes: IconSizes) -> Self {
        let groups = Rc::new(VecModel::default());
        let items = Rc::new(VecModel::default());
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
        data.set_single(frame.kind == Kind::Single);
        data.set_dense(frame.dense);
        data.set_row_height(frame.pitch - 2.0);
        data.set_body_y(body.y);
        data.set_body_height(body.height);
        data.set_groups(ModelRc::from(groups.clone()));
        data.set_items(ModelRc::from(items.clone()));
        Self {
            frame,
            scroll: Scroll::default(),
            ids: Vec::new(),
            groups,
            items,
            icons: HashMap::new(),
        }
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

    /// The window behind item `index` of the model.
    pub(crate) fn id(&self, index: i32) -> Option<isize> {
        self.ids.get(usize::try_from(index).ok()?).copied()
    }

    /// Returns where the live preview should go.
    pub(crate) fn render(&mut self, ui: &SwitcherWindow, session: &Session) -> Option<Wish> {
        let shown = session.view();
        let counts: Vec<usize> = shown.columns.iter().map(|c| c.windows.len()).collect();
        let flat = shown.flat();
        let at = session
            .selected()
            .and_then(|id| flat.iter().position(|&other| other == id));
        let layout = self.frame.arrange(&counts, at, &mut self.scroll);
        let picture = Picture {
            session,
            flat,
            shown,
            layout,
        };
        self.render_header(ui, session);
        self.render_items(&picture);
        self.render_groups(&picture);
        self.render_pane(ui, &picture)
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
        let pictures = self
            .icons
            .get(identity)
            .map(|p| if for_caption { &p.caption } else { &p.row });
        ItemView {
            title: window.label.as_str().into(),
            // the tooltip holds the full title
            full_title: window.title.as_str().into(),
            name: item_name(window, app).into(),
            minimized: window.minimized,
            warning: window.elevated || window.hung,
            has_icon: pictures.is_some(),
            icon: pictures.map(|p| p.icon.clone()).unwrap_or_default(),
            shadow: pictures.map(|p| p.shadow.clone()).unwrap_or_default(),
            ..ItemView::default()
        }
    }

    fn render_items(&mut self, picture: &Picture<'_>) {
        let mut ids = Vec::with_capacity(picture.session.list().len());
        let mut rows = Vec::with_capacity(ids.capacity());
        for app in &picture.session.list().apps {
            for window in &app.windows {
                let mut row = self.item(&app.identity, &app.name, window, false);
                row.selected = picture.session.selected() == Some(window.id);
                place_item(&mut row, picture, window.id);
                ids.push(window.id);
                rows.push(row);
            }
        }
        self.ids = ids;
        sync(&self.items, rows);
    }

    /// One element over the rows of each app, so that screen readers hear the group.
    fn render_groups(&self, picture: &Picture<'_>) {
        let apps = &picture.session.list().apps;
        let mut start = 0;
        let mut groups = Vec::with_capacity(picture.shown.columns.len());
        for (c, column) in picture.shown.columns.iter().enumerate() {
            let end = start + column.windows.len();
            let visible = (start..end)
                .filter_map(|flat| flat.checked_sub(picture.layout.first))
                .filter_map(|i| picture.layout.rows.get(i))
                .map(|row| row.rect);
            // a group split over two lanes is told by its first part
            let area = visible.reduce(|a, b| {
                if a.x == b.x {
                    RectF {
                        height: b.y + b.height - a.y,
                        ..a
                    }
                } else {
                    a
                }
            });
            let area = area.or_else(|| picture.layout.pane.map(|pane| pane.caption));
            if let (Some(area), Some(app)) = (area, apps.get(column.app)) {
                groups.push(GroupView {
                    id: format!("sw-app-{c}").into(),
                    name: app.name.as_str().into(),
                    x: area.x,
                    y: area.y,
                    width: area.width,
                    height: area.height,
                });
            }
            start = end;
        }
        sync(&self.groups, groups);
    }

    fn render_pane(&self, ui: &SwitcherWindow, picture: &Picture<'_>) -> Option<Wish> {
        let data = ui.global::<SwitcherData<'_>>();
        data.set_lane_line(picture.layout.lane_line.unwrap_or_default());
        let pane = picture.layout.pane;
        data.set_pane_line(pane.and_then(|p| p.line).unwrap_or_default());
        let selected = picture.session.selected();
        let found = selected.and_then(|id| picture.session.list().window(id));
        data.set_has_preview(found.is_some() && pane.is_some());
        let ((app, window), pane) = found.zip(pane)?;
        data.set_caption_x(pane.caption.x);
        data.set_caption_y(pane.caption.y);
        data.set_caption_width(pane.caption.width);
        data.set_caption_app(app.name.as_str().into());
        let mut caption = self.item(&app.identity, &app.name, window, true);
        let index = self.ids.iter().position(|&id| id == window.id);
        if let Some(row) = index.and_then(|i| self.items.row_data(i)) {
            caption.id = row.id;
            caption.digit = row.digit;
        }
        data.set_caption(caption);
        let preview_pic = self.icons.get(&app.identity).map(|p| &p.preview);
        data.set_preview_has_icon(preview_pic.is_some());
        data.set_preview_icon(preview_pic.map(|p| p.icon.clone()).unwrap_or_default());
        data.set_preview_shadow(preview_pic.map(|p| p.shadow.clone()).unwrap_or_default());
        data.set_preview_x(pane.slot.x);
        data.set_preview_y(pane.slot.y);
        data.set_preview_width(pane.slot.width);
        data.set_preview_height(pane.slot.height);
        data.set_preview_minimized(window.minimized);
        (!window.minimized && window.on_screen).then_some(Wish {
            window: window.id,
            area: pane.slot,
        })
    }
}

/// The row's place, id and digit. With one window the caption carries them instead.
fn place_item(row: &mut ItemView, picture: &Picture<'_>, window: isize) {
    let Some(flat) = picture.flat.iter().position(|&id| id == window) else {
        return;
    };
    let placed = flat
        .checked_sub(picture.layout.first)
        .and_then(|i| picture.layout.rows.get(i));
    // no rows at all: the one window of the opening
    if placed.is_none() && !picture.layout.rows.is_empty() {
        return;
    }
    row.id = format!("sw-item-{flat}").into();
    if flat < DIGITS {
        row.digit = (flat + 1).to_string().into();
    }
    if let Some(placed) = placed {
        row.shown = true;
        row.rule = placed.rule;
        row.x = placed.rect.x;
        row.y = placed.rect.y;
        row.width = placed.rect.width;
    }
}
