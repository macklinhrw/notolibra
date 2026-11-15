//! The grid (`Grid` and `Card` in `LibraryView.tsx`): every card laid out
//! once per size, width or list change (`library::layout`), only the cards
//! near the view drawn, thumbnails from disk (`crate::images::thumbs`) drawn
//! as GPU sprites, cover-cropped (contained in the Grid layout).
//!
//! - **Scrolling** is the view's own: trackpad deltas apply at once with
//!   macOS's momentum, and only this view redraws.
//! - **Selection:** click, ⌘-click, ⇧-click range, a rubber band from empty
//!   space with edge scrolling, and arrow keys by geometry (⇧ extends).
//! - **Dragging cards** onto a sidebar folder files them there (moving them
//!   out of the folder being viewed unless ⌥ is held); onto an artboard or
//!   into a note they go as [`LibraryDrag`].
//! - **Hold Z** to magnify the card under the pointer; Enter or Space opens
//!   the viewer; a double-click too.
//! - **Files dropped** from Finder are added to the library.

use super::{LibraryModel, LibraryView, ModelEvent};
use crate::images::GpuTextures;
use crate::images::thumbs::{Thumb, service};
use ::ui::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use library::controller::{SelectMode, ViewPatch};
use library::grid::{GridCommand, INSET, Key};
use library::layout::{Direction, GridLayout, Layout, layout_grid, neighbour, shown};

// Vim mode's `h` `j` `k` `l` in the grid (docs/keymaps.md → Canvases): the
// arrows' moves, as registry actions; the arrows stay the grid's own.
actions!(library_grid, [GridLeft, GridRight, GridUp, GridDown]);
use library::model::{FileKind, LibraryItem, file_kind, item_path};
use library::query::Scope;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub use crate::library_drag::LibraryDrag;

/// A press on the grid, before it becomes a click, a band or a drag.
struct Press {
    index: Option<usize>,
    at: Point<Pixels>,
    modifiers: Modifiers,
    dragging: bool,
}

struct Band {
    start: (f64, f64),
    end: (f64, f64),
    base: Vec<String>,
}

pub struct LibraryGrid {
    model: Entity<LibraryModel>,
    view: WeakEntity<LibraryView>,
    focus: FocusHandle,
    /// The content's offset (`scrollTop`).
    pub scroll: f64,
    /// The grid's bounds last frame.
    pub bounds: Bounds<Pixels>,
    items: Arc<Vec<Arc<LibraryItem>>>,
    layout: Arc<GridLayout>,
    /// What the layout was made for: items, layout, width, size.
    layout_key: (usize, u64, Layout, i64, i64),
    press: Option<Press>,
    band: Option<Band>,
    hover: Option<usize>,
    /// The hovered video card's player.
    #[cfg(target_os = "macos")]
    hover_video: Option<(usize, super::player::Player)>,
    /// Z held: the card under the pointer is magnified.
    magnify: bool,
    owner: u64,
    listener: u64,
    /// Frame timing for the perf check.
    pub frames: Option<Vec<(Instant, Duration)>>,
    /// Whether the last frame drew every card in view at its sharpest.
    pub all_shown: bool,
    _wake: Task<()>,
    _model: Subscription,
}

impl LibraryGrid {
    pub fn new(model: Entity<LibraryModel>, view: WeakEntity<LibraryView>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.subscribe(&model, |this, _, event: &ModelEvent, cx| match event {
            ModelEvent::Data | ModelEvent::View => {
                this.refresh_items(cx);
                cx.notify();
            }
            ModelEvent::Selection => cx.notify(),
            _ => {}
        });
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
        let listener = service().subscribe(move || drop(tx.unbounded_send(())));
        let wake = cx.spawn(async move |this, cx| {
            use futures::StreamExt as _;
            while rx.next().await.is_some() {
                while rx.try_recv().is_ok() {}
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        let owner = GpuTextures::new_owner(cx);
        cx.on_release(|this: &mut Self, cx| {
            service().unsubscribe(this.listener);
            GpuTextures::global(cx).release_owner(this.owner);
        })
        .detach();
        let mut grid = LibraryGrid {
            model,
            view,
            focus: cx.focus_handle(),
            scroll: 0.,
            bounds: Bounds::default(),
            items: Arc::new(Vec::new()),
            layout: Arc::new(GridLayout::default()),
            layout_key: (0, 0, Layout::Justified, 0, 0),
            press: None,
            band: None,
            hover: None,
            #[cfg(target_os = "macos")]
            hover_video: None,
            magnify: false,
            owner,
            listener,
            frames: None,
            all_shown: false,
            _wake: wake,
            _model: subscription,
        };
        grid.refresh_items(cx);
        grid
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    /// The visible items changed (an edit, a new scope or search): back to the top
    /// when what is shown changed, as `scrollTop = 0` on a scope, search or filter change.
    fn refresh_items(&mut self, cx: &mut Context<Self>) {
        let items = self.model.update(cx, |m, _| m.controller.visible());
        if !Arc::ptr_eq(&items, &self.items) {
            let same_view = self.layout_key.1 == self.model.read(cx).controller.view_version;
            if !same_view {
                self.scroll = 0.;
            }
            self.items = items;
        }
    }

    pub fn layout(&self) -> &Arc<GridLayout> {
        &self.layout
    }

    pub fn items(&self) -> &Arc<Vec<Arc<LibraryItem>>> {
        &self.items
    }

    /// Lays the cards out again if the items, layout, width or size changed.
    fn ensure_layout(&mut self, width: f64, cx: &App) {
        let view = &self.model.read(cx).controller.view;
        let key = (
            Arc::as_ptr(&self.items) as usize,
            self.model.read(cx).controller.view_version,
            view.layout,
            width.round() as i64,
            view.size.round() as i64,
        );
        if key.0 == self.layout_key.0 && key.2 == self.layout_key.2 && key.3 == self.layout_key.3 && key.4 == self.layout_key.4 {
            self.layout_key.1 = key.1;
            return;
        }
        let sizes: Vec<(Option<f64>, Option<f64>)> = self.items.iter().map(|i| (i.w, i.h)).collect();
        self.layout = Arc::new(layout_grid(&sizes, view.layout, width, view.size, view.layout != Layout::List));
        self.layout_key = key;
    }

    fn content_height(&self) -> f64 {
        self.layout.height + if self.model_layout_list() { 30. } else { 0. } + INSET * 2.
    }

    fn model_layout_list(&self) -> bool {
        self.layout.label == 0. && self.layout.tiles.first().is_some_and(|t| t.h == library::layout::LIST_ROW)
    }

    pub fn scroll_by(&mut self, dy: f64, cx: &mut Context<Self>) {
        let max = (self.content_height() - f64::from(self.bounds.size.height)).max(0.);
        let next = (self.scroll + dy).clamp(0., max);
        if (next - self.scroll).abs() > 0.01 {
            self.scroll = next;
            cx.notify();
        }
    }

    /// Card index at a window point.
    fn hit(&self, at: Point<Pixels>) -> Option<usize> {
        let (x, y) = self.content_point(at);
        let label = self.layout.label;
        self.layout.tiles.iter().find(|t| x >= t.x && x <= t.x + t.w && y >= t.y && y <= t.y + t.h + label).map(|t| t.index)
    }

    /// A window point in content coordinates (`point`).
    fn content_point(&self, at: Point<Pixels>) -> (f64, f64) {
        let list_head = if self.model_layout_list() { 30. } else { 0. };
        (f64::from(at.x - self.bounds.origin.x) - INSET, f64::from(at.y - self.bounds.origin.y) - INSET + self.scroll - list_head)
    }

    fn id_at(&self, index: usize) -> Option<String> {
        self.items.get(index).map(|i| i.id.clone())
    }

    /// A video card under the pointer plays, muted and looping
    /// (`.library-hover-video`); not in the list layout.
    fn sync_hover_video(&mut self, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        {
            let wanted = self
                .hover
                .filter(|_| !self.model_layout_list())
                .and_then(|i| self.items.get(i).map(|item| (i, item.clone())))
                .filter(|(_, item)| file_kind(&item.ext) == FileKind::Video);
            if self.hover_video.as_ref().map(|(i, _)| *i) == wanted.as_ref().map(|(i, _)| *i) {
                return;
            }
            self.hover_video = wanted.and_then(|(index, item)| {
                let absolute = self.model.read(cx).absolute(&item.src);
                let player = super::player::Player::open(&absolute, true)?;
                player.set_muted(true);
                player.play();
                Some((index, player))
            });
        }
        #[cfg(not(target_os = "macos"))]
        let _ = cx;
    }

    /// Moving over the playing card scrubs it (`currentTime = x / width × duration`).
    fn scrub_hover_video(&mut self, at: Point<Pixels>) {
        #[cfg(target_os = "macos")]
        if let Some((index, player)) = &self.hover_video
            && let Some(tile) = self.layout.tiles.iter().find(|t| t.index == *index)
            && let Some(duration) = player.duration()
        {
            let (x, _) = self.content_point(at);
            player.seek(((x - tile.x) / tile.w.max(1.)).clamp(0., 0.999) * duration);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = at;
    }

    /// Whether a card's video is playing under the pointer (verification runs).
    pub fn hover_video_for_test(&self) -> Option<(usize, bool, f64)> {
        #[cfg(target_os = "macos")]
        return self.hover_video.as_ref().map(|(i, p)| (*i, p.playing(), p.position()));
        #[cfg(not(target_os = "macos"))]
        None
    }

    /// The cards a drag starting now carries (`dragStart`): the pressed card's
    /// selection if it is in it, else the card alone.
    fn dragged_paths(&self, cx: &App) -> Vec<String> {
        let Some(item) = self.press.as_ref().and_then(|p| p.index).and_then(|i| self.items.get(i)) else { return Vec::new() };
        let controller = &self.model.read(cx).controller;
        let selection = &controller.view.selection;
        let ids: Vec<&String> = if selection.contains(&item.id) { selection.iter().collect() } else { vec![&item.id] };
        ids.into_iter().filter_map(|id| controller.item(id)).map(|item| item_path(&item.src)).collect()
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let index = self.hit(event.position);
        if index.is_none() && event.button == MouseButton::Left {
            // Only a card starts a drag out of the grid (`on_drag` on the grid's element).
            cx.stop_propagation();
        }
        if event.button == MouseButton::Right {
            if let Some(id) = index.and_then(|i| self.id_at(i)) {
                let selected = self.model.read(cx).controller.view.selection.contains(&id);
                if !selected {
                    self.model.update(cx, |m, cx| m.act(cx, |c| c.select(&id, SelectMode::Replace)));
                }
            }
            cx.notify();
            return;
        }
        if event.button != MouseButton::Left {
            return;
        }
        if event.click_count == 2
            && let Some(id) = index.and_then(|i| self.id_at(i))
        {
            self.model.update(cx, |m, cx| m.act(cx, |c| library::adding::open_viewer(c, Some(&id))));
            return;
        }
        if index.is_none() {
            // A band from empty space; ⇧ or ⌘ keeps the selection.
            let keep = event.modifiers.shift || event.modifiers.platform;
            let base = if keep { self.model.read(cx).controller.view.selection.clone() } else { Vec::new() };
            if !keep {
                self.model.update(cx, |m, cx| m.act(cx, |c| c.set_selection(Vec::new())));
            }
            let start = self.content_point(event.position);
            self.band = Some(Band { start, end: start, base });
        }
        self.press = Some(Press { index, at: event.position, modifiers: event.modifiers, dragging: false });
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            let hover = self.hit(event.position).filter(|_| self.bounds.contains(&event.position));
            if hover != self.hover {
                self.hover = hover;
                self.sync_hover_video(cx);
                cx.notify();
            }
            self.scrub_hover_video(event.position);
            return;
        }
        if self.band.is_some() {
            let end = self.content_point(event.position);
            let band = self.band.as_mut().unwrap();
            band.end = end;
            let hits = library::grid::band_hits(&self.layout, band.start, band.end);
            let ids: Vec<String> = hits.into_iter().filter_map(|i| self.items.get(i).map(|item| item.id.clone())).collect();
            let selection = library::grid::band_selection(&band.base, ids);
            self.model.update(cx, |m, cx| m.act(cx, |c| c.set_selection(selection)));
            // Edge auto-scroll.
            let (top, bottom) = (f64::from(self.bounds.origin.y), f64::from(self.bounds.origin.y + self.bounds.size.height));
            let step = library::grid::edge_scroll(f64::from(event.position.y), top, bottom);
            if step != 0. {
                self.scroll_by(step, cx);
            }
            cx.notify();
            return;
        }
        let Some(press) = &mut self.press else { return };
        let Some(index) = press.index else { return };
        let moved = (event.position.x - press.at.x).abs() + (event.position.y - press.at.y).abs();
        if !press.dragging && moved > px(5.) && !self.model.read(cx).controller.readonly {
            press.dragging = true;
            // `dragStart`: the card joins (or becomes) the selection.
            if let Some(id) = self.items.get(index).map(|i| i.id.clone()) {
                let selection = self.model.read(cx).controller.view.selection.clone();
                if !selection.contains(&id) {
                    self.model.update(cx, |m, cx| m.act(cx, |c| c.select(&id, SelectMode::Replace)));
                }
            }
        }
        if press.dragging {
            let position = event.position;
            self.model.update(cx, |m, cx| {
                let ids = m.controller.view.selection.clone();
                m.drop_over = m.drop_targets.iter().find(|(b, _)| b.contains(&position)).map(|(_, id)| id.clone());
                m.dragging = Some((ids, position));
                cx.emit(ModelEvent::Status);
            });
        }
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if event.button != MouseButton::Left {
            return;
        }
        self.band = None;
        let Some(press) = self.press.take() else { return };
        if press.dragging {
            self.model.update(cx, |m, cx| {
                let target = m.drop_over.take();
                if let (Some((ids, _)), Some(Some(folder))) = (m.dragging.take(), target) {
                    let (move_out, from) = library::sidebar::folder_drop(&m.controller.view.scope, event.modifiers.alt);
                    m.act(cx, |c| c.file(&ids, &folder, move_out, from.as_deref()));
                }
                m.dragging = None;
                cx.emit(ModelEvent::Status);
            });
            cx.notify();
            return;
        }
        if let Some(index) = press.index
            && let Some(id) = self.id_at(index)
        {
            let mode = if press.modifiers.shift {
                SelectMode::Extend
            } else if press.modifiers.platform || press.modifiers.control {
                SelectMode::Toggle
            } else {
                SelectMode::Replace
            };
            self.model.update(cx, |m, cx| m.act(cx, |c| c.select(&id, mode)));
        }
        cx.notify();
    }

    fn wheel(&mut self, event: &ScrollWheelEvent, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(40.));
        self.scroll_by(-f64::from(delta.y), cx);
    }

    /// The grid's keys (`keyDown`).
    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let stroke = &event.keystroke;
        let m = &stroke.modifiers;
        if stroke.key == "z" && !m.platform && !m.control && !m.alt {
            if !self.magnify {
                self.magnify = true;
                cx.notify();
            }
            return true;
        }
        let key = Key {
            key: dom_key(stroke),
            code: crate::artboard::canvas::key_code(&stroke.key).unwrap_or_default(),
            r#mod: m.platform || m.control,
            shift: m.shift,
            alt: m.alt,
        };
        let (scope, selected, readonly) = {
            let c = &self.model.read(cx).controller;
            (c.view.scope.clone(), !c.view.selection.is_empty(), c.readonly)
        };
        let Some(command) = library::grid::grid_key(&key, &scope, selected, readonly) else { return false };
        self.run(command, window, cx);
        true
    }

    pub fn run(&mut self, command: GridCommand, window: &mut Window, cx: &mut Context<Self>) {
        let model = self.model.clone();
        match command {
            GridCommand::Move { direction, extend } => {
                let from = model.read(cx).controller.view.selection.last().cloned();
                let next = match from.and_then(|id| self.items.iter().position(|i| i.id == id)) {
                    Some(index) => neighbour(&self.layout, index, direction),
                    None => (!self.items.is_empty()).then_some(0),
                };
                if let Some(index) = next
                    && let Some(id) = self.id_at(index)
                {
                    model.update(cx, |m, cx| m.act(cx, |c| c.select(&id, if extend { SelectMode::Extend } else { SelectMode::Replace })));
                    if let Some(top) = library::grid::scroll_into_view(
                        &self.layout,
                        index,
                        self.scroll - INSET,
                        f64::from(self.bounds.size.height) - INSET * 2.,
                    ) {
                        self.scroll = (top + INSET).max(0.);
                    }
                }
            }
            GridCommand::SelectAll => {
                let ids: Vec<String> = self.items.iter().map(|i| i.id.clone()).collect();
                model.update(cx, |m, cx| m.act(cx, |c| c.set_selection(ids)));
            }
            GridCommand::Undo => model.update(cx, |m, cx| m.act(cx, |c| c.undo())),
            GridCommand::Redo => model.update(cx, |m, cx| m.act(cx, |c| c.redo())),
            GridCommand::FocusSearch => {
                if let Some(view) = self.view.upgrade() {
                    let toolbar = view.read(cx).toolbar.clone();
                    toolbar.update(cx, |t, cx| t.focus_search(window, cx));
                }
            }
            GridCommand::ToggleFilters => model.update(cx, |m, cx| {
                let show = !m.controller.view.show_filters;
                m.act(cx, |c| c.set_view(ViewPatch { show_filters: Some(show), ..Default::default() }))
            }),
            GridCommand::Layout(layout) => {
                model.update(cx, |m, cx| m.act(cx, |c| c.set_view(ViewPatch { layout: Some(layout), ..Default::default() })))
            }
            GridCommand::Scope(scope) => model.update(cx, |m, cx| m.act(cx, |c| c.set_view(super::scope_patch(scope)))),
            GridCommand::OpenViewer => model.update(cx, |m, cx| m.act(cx, |c| library::adding::open_viewer(c, None))),
            GridCommand::Trash => self.trash_selection(window, cx),
            GridCommand::Rate(rating) => model.update(cx, |m, cx| {
                let ids = m.controller.view.selection.clone();
                m.act(cx, |c| c.rate(&ids, rating));
            }),
            GridCommand::ClearSelection => model.update(cx, |m, cx| m.act(cx, |c| c.set_selection(Vec::new()))),
            GridCommand::FocusTags => {
                if let Some(view) = self.view.upgrade() {
                    let inspector = view.read(cx).inspector.clone();
                    inspector.update(cx, |i, cx| i.focus_tags(window, cx));
                }
            }
            GridCommand::Reshuffle => model.update(cx, |m, cx| {
                let seed = (library::model::random_unit() * 1e9).floor();
                m.act(cx, |c| c.set_view(ViewPatch { seed: Some(seed), ..Default::default() }))
            }),
            GridCommand::TogglePanels => model.update(cx, |m, cx| {
                let both = m.controller.view.show_sidebar || m.controller.view.show_inspector;
                m.act(cx, |c| c.set_view(ViewPatch { show_sidebar: Some(!both), show_inspector: Some(!both), ..Default::default() }))
            }),
        }
        cx.notify();
    }

    /// ⌫: to the trash (with a notice), or in the trash, delete after asking.
    pub fn trash_selection(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let (ids, in_trash, readonly) = {
            let c = &self.model.read(cx).controller;
            (c.view.selection.clone(), c.view.scope == Scope::Trash, c.readonly)
        };
        if ids.is_empty() || readonly {
            return;
        }
        if in_trash {
            if let Some(view) = self.view.upgrade() {
                view.update(cx, |view, cx| view.open_dialog(super::dialogs::Dialog::ConfirmEmpty { ids: Some(ids) }, cx));
            }
            return;
        }
        self.model.update(cx, |m, cx| {
            m.act(cx, |c| c.trash(&ids));
            m.toast(library::adding::trash_notice(ids.len()), cx);
        });
    }

    fn key_up(&mut self, event: &KeyUpEvent, cx: &mut Context<Self>) {
        if event.keystroke.key == "z" && self.magnify {
            self.magnify = false;
            cx.notify();
        }
    }
}

/// gpui's key as the DOM's `KeyboardEvent.key`.
pub fn dom_key(stroke: &Keystroke) -> String {
    match stroke.key.as_str() {
        "left" => "ArrowLeft".into(),
        "right" => "ArrowRight".into(),
        "up" => "ArrowUp".into(),
        "down" => "ArrowDown".into(),
        "space" => " ".into(),
        "enter" => "Enter".into(),
        "backspace" => "Backspace".into(),
        "delete" => "Delete".into(),
        "escape" => "Escape".into(),
        "tab" => "Tab".into(),
        "home" => "Home".into(),
        "end" => "End".into(),
        key => stroke.key_char.clone().filter(|c| !c.is_empty() && !stroke.modifiers.platform).unwrap_or_else(|| key.to_owned()),
    }
}

/// The item context menu (`contextItems`) or the empty grid's.
fn grid_menu(
    menu: PopupMenu,
    model: Entity<LibraryModel>,
    view: WeakEntity<LibraryView>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let (ids, readonly, scope) = {
        let c = &model.read(cx).controller;
        (c.view.selection.clone(), c.readonly, c.view.scope.clone())
    };
    let row = |label: &'static str, icon: &'static str| PopupMenuItem::new(label).icon(::ui::menu::icon(icon));
    if ids.is_empty() {
        let (m1, m2, m3) = (model.clone(), view.clone(), model.clone());
        let mut menu = menu;
        if !readonly {
            menu = menu.item(row("Add files…", "plus").on_click(move |_, _, cx| m1.update(cx, |m, cx| m.choose_files(cx)))).item(
                row("Add from address…", "link-2").on_click(move |_, window, cx| {
                    let _ = m2.update(cx, |v, cx| {
                        let dialog = super::dialogs::Dialog::url_in(window, cx);
                        v.open_dialog(dialog, cx)
                    });
                }),
            );
        }
        return menu.item(PopupMenuItem::new("Select all").on_click(move |_, _, cx| {
            m3.update(cx, |m, cx| {
                let all: Vec<String> = m.controller.visible().iter().map(|i| i.id.clone()).collect();
                m.act(cx, |c| c.set_selection(all));
            })
        }));
    }
    let (items, folders) = {
        let c = &model.read(cx).controller;
        let items: Vec<Arc<LibraryItem>> = c.data.items.iter().filter(|i| ids.contains(&i.id)).cloned().collect();
        let folders: Vec<(String, String, usize)> =
            library::sidebar::folder_picker(&c.data).into_iter().map(|(f, depth)| (f.id.clone(), f.name.clone(), depth)).collect();
        (items, folders)
    };
    let one = (items.len() == 1).then(|| items[0].clone());
    let trashed = items.iter().all(|i| i.deleted.is_some());
    let mut menu = menu;
    let m = model.clone();
    let first = ids[0].clone();
    menu = menu.item(
        row("Open", "eye").on_click(move |_, _, cx| m.update(cx, |m, cx| m.act(cx, |c| library::adding::open_viewer(c, Some(&first))))),
    );
    if let Some(one) = &one {
        let (v1, v2) = (view.clone(), view.clone());
        let (p1, p2) = (item_path(&one.src), item_path(&one.src));
        menu = menu
            .item(row("Open file", "external-link").on_click(move |_, _, cx| {
                let _ = v1.update(cx, |v, cx| v.follow(&p1, cx));
            }))
            .item(row("Reveal in Files", "folder-open").on_click(move |_, _, cx| {
                let _ = v2.update(cx, |v, cx| v.reveal(&p2, cx));
            }));
    }
    let embeds: Vec<String> = items.iter().map(|i| format!("![[{}]]", item_path(&i.src))).collect();
    let m = model.clone();
    menu = menu.item(row(if items.len() > 1 { "Copy embeds" } else { "Copy embed" }, "copy").on_click(move |_, _, cx| {
        crate::app_clipboard::write_text(embeds.join("\n"), cx);
        m.update(cx, |m, cx| m.toast("Copied embeds", cx));
    }));
    if let Some(url) = one.as_ref().and_then(|o| o.url.clone()) {
        menu = menu.item(row("Open source address", "link-2").on_click(move |_, _, cx| cx.open_url(&url)));
    }
    if !readonly && !trashed {
        let (m1, ids1) = (model.clone(), ids.clone());
        menu =
            menu.separator().submenu_with_icon(Some(::ui::menu::icon("folder-input")), "Add to folder", window, cx, move |menu, _, _| {
                if folders.is_empty() {
                    return menu.label("No folders yet");
                }
                folders.iter().fold(menu, |menu, (id, name, depth)| {
                    let (m, ids, id) = (m1.clone(), ids1.clone(), id.clone());
                    menu.item(
                        PopupMenuItem::new(format!("{}{name}", "   ".repeat(*depth)))
                            .on_click(move |_, _, cx| m.update(cx, |m, cx| m.apply(cx, |c| c.file(&ids, &id, false, None)))),
                    )
                })
            });
        if let Scope::Folder { id } = &scope {
            let (m, ids, id) = (model.clone(), ids.clone(), id.clone());
            menu = menu.item(
                row("Remove from this folder", "minus")
                    .on_click(move |_, _, cx| m.update(cx, |m, cx| m.apply(cx, |c| c.unfile(&ids, &id)))),
            );
        }
        let (m2, ids2) = (model.clone(), ids.clone());
        menu = menu.submenu_with_icon(Some(::ui::menu::icon("star")), "Rating", window, cx, move |menu, _, _| {
            [5u8, 4, 3, 2, 1, 0].into_iter().fold(menu, |menu, rating| {
                let (m, ids) = (m2.clone(), ids2.clone());
                let label = if rating > 0 { "★".repeat(rating as usize) } else { "No rating".into() };
                menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| m.update(cx, |m, cx| m.apply(cx, |c| c.rate(&ids, rating)))))
            })
        });
        let (m, ids) = (model.clone(), ids.clone());
        menu = menu.separator().item(row("Move to trash", "trash").on_click(move |_, _, cx| {
            m.update(cx, |m, cx| {
                m.act(cx, |c| c.trash(&ids));
                m.toast(library::adding::trash_notice(ids.len()), cx);
            })
        }));
    }
    if !readonly && trashed {
        let (m, ids1, v, ids2) = (model.clone(), ids.clone(), view.clone(), ids.clone());
        menu = menu
            .separator()
            .item(row("Restore", "rotate-ccw").on_click(move |_, _, cx| m.update(cx, |m, cx| m.apply(cx, |c| c.restore(&ids1)))))
            .item(row("Delete permanently", "trash").on_click(move |_, _, cx| {
                let _ = v.update(cx, |v, cx| v.open_dialog(super::dialogs::Dialog::ConfirmEmpty { ids: Some(ids2.clone()) }, cx));
            }));
    }
    menu
}

impl Focusable for LibraryGrid {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for LibraryGrid {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (model, view) = (self.model.clone(), self.view.clone());
        let accent = ::ui::colors(cx).accent;
        // A press on a card can drag it (and the selection it is in) out of the
        // library; which cards is read when the drag starts. Presses elsewhere
        // never reach this (`mouse_down`).
        let readonly = self.model.read(cx).controller.readonly;
        let grid = cx.entity().downgrade();
        div()
            .id("library-grid")
            .when(!readonly, |div| {
                div.on_drag(LibraryDrag::default(), move |drag, _, _, cx| {
                    let paths = grid.upgrade().map(|grid| grid.read(cx).dragged_paths(cx)).unwrap_or_default();
                    drag.set_paths(paths);
                    cx.new(|_| drag.clone())
                })
            })
            .key_context("Library")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .on_action(cx.listener(|this, _: &GridLeft, window, cx| {
                this.run(GridCommand::Move { direction: Direction::Left, extend: false }, window, cx)
            }))
            .on_action(cx.listener(|this, _: &GridRight, window, cx| {
                this.run(GridCommand::Move { direction: Direction::Right, extend: false }, window, cx)
            }))
            .on_action(cx.listener(|this, _: &GridUp, window, cx| {
                this.run(GridCommand::Move { direction: Direction::Up, extend: false }, window, cx)
            }))
            .on_action(cx.listener(|this, _: &GridDown, window, cx| {
                this.run(GridCommand::Move { direction: Direction::Down, extend: false }, window, cx)
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.key_down(event, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_key_up(cx.listener(|this, event: &KeyUpEvent, _, cx| this.key_up(event, cx)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                let paths = paths.paths().to_vec();
                this.model.update(cx, |m, cx| m.add_paths(paths, cx));
            }))
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.border_2().border_color(accent))
            .child(GridElement { grid: cx.entity().downgrade() })
            .context_menu(move |menu, window, cx| grid_menu(menu, model.clone(), view.clone(), window, cx))
    }
}

struct GridElement {
    grid: WeakEntity<LibraryGrid>,
}

impl IntoElement for GridElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

/// The empty library's welcome (`EmptyLibrary`) or the empty view's line.
fn empty_note(library_empty: bool, readonly: bool, filtered: bool) -> Option<&'static str> {
    if library_empty {
        Some(if readonly {
            "Your library is empty"
        } else {
            "Your library is empty. Drop images and files here, paste them, or drag files in from Files. Everything you add is copied into a folder in your vault, ready to embed in notes."
        })
    } else if filtered {
        Some("Nothing here matches the search and filters.")
    } else {
        Some("Nothing here.")
    }
}

impl Element for GridElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let grid = self.grid.upgrade()?;
        grid.update(cx, |grid, cx| {
            grid.bounds = bounds;
            grid.ensure_layout(f64::from(bounds.size.width) - INSET * 2., cx);
            let max = (grid.content_height() - f64::from(bounds.size.height)).max(0.);
            grid.scroll = grid.scroll.clamp(0., max);
        });
        Some(window.insert_hitbox(bounds, HitboxBehavior::Normal))
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(hitbox) = hitbox.take() else { return };
        let Some(grid) = self.grid.upgrade() else { return };
        let started = Instant::now();
        GpuTextures::global(cx).collect(window);
        let colors = *::ui::colors(cx);
        let more = window.with_content_mask(Some(ContentMask { bounds }), |window| {
            grid.update(cx, |grid, cx| paint_grid(grid, bounds, &colors, window, cx))
        });
        service().tick();
        if more {
            window.request_animation_frame();
        }
        grid.update(cx, |grid, _| {
            grid.all_shown = !more;
            if let Some(frames) = &mut grid.frames {
                frames.push((started, started.elapsed()));
            }
        });
        window.on_mouse_event({
            let (grid, hitbox) = (grid.clone(), hitbox.clone());
            move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && hitbox.is_hovered(window) {
                    grid.update(cx, |grid, cx| grid.mouse_down(event, window, cx));
                }
            }
        });
        window.on_mouse_event({
            let (grid, hitbox) = (grid.clone(), hitbox.clone());
            move |event: &MouseMoveEvent, phase, window, cx| {
                let pressed = event.pressed_button.is_some();
                if (pressed && phase == DispatchPhase::Capture)
                    || (!pressed && phase == DispatchPhase::Bubble && (hitbox.is_hovered(window) || grid.read(cx).hover.is_some()))
                {
                    grid.update(cx, |grid, cx| grid.mouse_move(event, cx));
                }
            }
        });
        window.on_mouse_event({
            let grid = grid.clone();
            move |event: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    grid.update(cx, |grid, cx| grid.mouse_up(event, cx));
                }
            }
        });
        window.on_mouse_event({
            let (grid, hitbox) = (grid.clone(), hitbox.clone());
            move |event: &ScrollWheelEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window) {
                    grid.update(cx, |grid, cx| grid.wheel(event, cx));
                    cx.stop_propagation();
                }
            }
        });
    }
}

fn text_line(text: &str, size: f32, weight: FontWeight, color: Hsla, window: &mut Window) -> ShapedLine {
    let font = Font { family: "Inter".into(), weight, ..Font::default() };
    let run = TextRun { len: text.len(), font, color, background_color: None, underline: None, strikethrough: None };
    window.text_system().shape_line(SharedString::from(text.to_owned()), px(size), &[run], None)
}

/// A line cut with an ellipsis to fit `width`.
fn fitted(text: &str, size: f32, weight: FontWeight, color: Hsla, width: f32, window: &mut Window) -> ShapedLine {
    let line = text_line(text, size, weight, color, window);
    if f32::from(line.width) <= width {
        return line;
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let candidate: String = chars[..mid].iter().collect::<String>() + "…";
        if f32::from(text_line(&candidate, size, weight, color, window).width) <= width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    text_line(&(chars[..lo].iter().collect::<String>() + "…"), size, weight, color, window)
}

/// Draws a thumbnail into `rect`, covering it (cropped) or contained.
fn paint_thumb(
    texture: &crate::images::Texture,
    size: (u32, u32),
    rect: Bounds<Pixels>,
    contain: bool,
    radius: Pixels,
    owner: u64,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if !GpuTextures::global(cx).admit(texture, owner) {
        return false;
    }
    let (tw, th) = (size.0.max(1) as f32, size.1.max(1) as f32);
    let (rw, rh) = (f32::from(rect.size.width), f32::from(rect.size.height));
    let scale = if contain { (rw / tw).min(rh / th) } else { (rw / tw).max(rh / th) };
    let (w, h) = (tw * scale, th * scale);
    let image =
        Bounds { origin: point(rect.origin.x + px((rw - w) / 2.), rect.origin.y + px((rh - h) / 2.)), size: gpui_kit::size(px(w), px(h)) };
    let clip = if contain { image } else { rect };
    let _ = window.paint_image(clip, image, Corners::all(radius), texture.0.clone(), 0, false);
    true
}

/// Draws the visible cards, the band, the scrollbar and the magnifier;
/// returns whether another frame is needed (thumbnails still uploading).
fn paint_grid(grid: &mut LibraryGrid, bounds: Bounds<Pixels>, colors: &::ui::Colors, window: &mut Window, cx: &mut App) -> bool {
    let (layout_kind, readonly, selection, filtered, library_empty) = {
        let c = &grid.model.read(cx).controller;
        (
            c.view.layout,
            c.readonly,
            c.view.selection.clone(),
            !c.view.search.is_empty() || c.view.filters.active() > 0,
            c.data.items.is_empty(),
        )
    };
    let selected: std::collections::HashSet<&str> = selection.iter().map(String::as_str).collect();
    let list = layout_kind == Layout::List;
    let contain = layout_kind == Layout::Grid;
    let vault = grid.model.read(cx).location.vault.clone();
    let scale = window.scale_factor();
    let origin = (f64::from(bounds.origin.x) + INSET, f64::from(bounds.origin.y) + INSET + if list { 30. } else { 0. } - grid.scroll);
    let height = f64::from(bounds.size.height);
    let mut more = false;
    let thumb_bg = colors.foreground.opacity(0.05);
    if grid.items.is_empty() {
        let note = empty_note(library_empty, readonly, filtered).unwrap_or_default();
        let line = fitted(note, 13., FontWeight::NORMAL, colors.muted_foreground, f32::from(bounds.size.width) - 48., window);
        let at = point(bounds.origin.x + (bounds.size.width - line.width) / 2., bounds.origin.y + bounds.size.height * 0.15);
        let _ = line.paint(at, px(18.), TextAlign::Left, None, window, cx);
        return false;
    }
    if list {
        // The sticky header row.
        let header =
            Bounds { origin: point(bounds.origin.x, bounds.origin.y), size: gpui_kit::size(bounds.size.width, px(28. + INSET as f32)) };
        window.paint_quad(fill(header, colors.document));
        let mut x = bounds.origin.x + px(INSET as f32 + 8. + 44. + 10.);
        for (label, width) in [("Name", 0.), ("Type", 60.), ("Dimensions", 110.), ("Size", 80.), ("Rating", 70.), ("Added", 100.)] {
            let line = text_line(label, 11., FontWeight::NORMAL, colors.muted_foreground, window);
            let _ = line.paint(point(x, bounds.origin.y + px(INSET as f32 + 7.)), px(14.), TextAlign::Left, None, window, cx);
            x += if width == 0. {
                px(((f64::from(bounds.size.width) - INSET * 2. - 8. * 2. - 44. - 440. - 60.) as f32).max(80.))
            } else {
                px(width + 10.)
            };
        }
    }
    let label_height = grid.layout.label;
    let layout = grid.layout.clone();
    let items = grid.items.clone();
    let hover = grid.hover;
    let mut magnify: Option<Arc<LibraryItem>> = None;
    for tile in shown(&layout, grid.scroll - INSET, height, height) {
        let Some(item) = items.get(tile.index) else { continue };
        let x = origin.0 + tile.x;
        let y = origin.1 + tile.y;
        let is_selected = selected.contains(item.id.as_str());
        let kind = file_kind(&item.ext);
        let absolute = vault.join(item_path(&item.src));
        if list {
            let row = Bounds { origin: crate::images::pt(x, y), size: gpui_kit::size(px(tile.w as f32), px(tile.h as f32)) };
            if is_selected {
                window.paint_quad(quad(row, px(6.), colors.accent.opacity(0.22), px(0.), transparent_black(), BorderStyle::Solid));
            } else if hover == Some(tile.index) {
                window.paint_quad(quad(row, px(6.), colors.hover, px(0.), transparent_black(), BorderStyle::Solid));
            }
            let thumb = Bounds { origin: crate::images::pt(x + 8. + 4., y + (tile.h - 36.) / 2.), size: gpui_kit::size(px(36.), px(36.)) };
            window.paint_quad(quad(thumb, px(4.), colors.hover, px(0.), transparent_black(), BorderStyle::Solid));
            if let Thumb::Ready { texture, size, exact } = service().get(&absolute, &item_path(&item.src), (64. * scale) as u32) {
                more |= !paint_thumb(&texture, size, thumb, false, px(4.), grid.owner, window, cx) || !exact;
            }
            let text = if is_selected { colors.foreground } else { colors.muted_foreground };
            let dims = match (item.w, item.h, item.duration) {
                (Some(w), Some(h), _) => format!("{w} × {h}"),
                (_, _, Some(d)) => library::grid::format_duration(d),
                _ => String::new(),
            };
            let name_width = ((tile.w - 8. * 2. - 44. - 440. - 60.) as f32).max(80.);
            let cells: [(String, f32, Hsla); 6] = [
                (item.name.clone(), name_width, colors.foreground),
                (item.ext.to_uppercase(), 60., text),
                (dims, 110., text),
                (library::grid::format_bytes(item.size), 80., text),
                (item.rating.map(|r| "★".repeat(r as usize)).unwrap_or_default(), 70., text),
                (
                    chrono::DateTime::from_timestamp_millis(item.added as i64)
                        .map(|d| d.with_timezone(&chrono::Local).format("%-m/%-d/%Y").to_string())
                        .unwrap_or_default(),
                    100.,
                    text,
                ),
            ];
            let mut cx_at = x + 8. + 44. + 10.;
            for (text, width, color) in cells {
                let line = fitted(&text, 12., FontWeight::NORMAL, color, width, window);
                let _ = line.paint(crate::images::pt(cx_at, y + tile.h / 2. - 8.), px(16.), TextAlign::Left, None, window, cx);
                cx_at += width as f64 + 10.;
            }
            continue;
        }
        let thumb = Bounds { origin: crate::images::pt(x, y), size: gpui_kit::size(px(tile.w as f32), px(tile.h as f32)) };
        window.paint_quad(quad(thumb, px(6.), thumb_bg, px(0.), transparent_black(), BorderStyle::Solid));
        let pixels = (tile.w.max(tile.h) * (scale as f64).min(2.)) as u32;
        match service().get(&absolute, &item_path(&item.src), pixels) {
            Thumb::Ready { texture, size, exact } => {
                more |= !paint_thumb(&texture, size, thumb, contain, px(6.), grid.owner, window, cx) || !exact;
            }
            Thumb::Pending => more = true,
            Thumb::Failed => {
                // `.library-missing`: a 26 px file-question icon over the kind, centred, 4 px apart.
                let line = text_line(
                    &if item.ext.is_empty() { "File".to_owned() } else { item.ext.to_uppercase() },
                    11.,
                    FontWeight::NORMAL,
                    colors.muted_foreground,
                    window,
                );
                let top = thumb.origin.y + (thumb.size.height - px(26. + 4. + 14.)) / 2.;
                let icon = Bounds {
                    origin: point(thumb.origin.x + (thumb.size.width - px(26.)) / 2., top),
                    size: gpui_kit::size(px(26.), px(26.)),
                };
                let _ = window.paint_svg(
                    icon,
                    crate::icons::path("file-question-mark"),
                    None,
                    TransformationMatrix::unit(),
                    colors.muted_foreground,
                    cx,
                );
                let at = point(thumb.origin.x + (thumb.size.width - line.width) / 2., top + px(30.));
                let _ = line.paint(at, px(14.), TextAlign::Left, None, window, cx);
            }
        }
        #[cfg(target_os = "macos")]
        if hover == Some(tile.index)
            && let Some((_, player)) = grid.hover_video.as_mut().filter(|(i, _)| *i == tile.index)
        {
            // `loop`.
            if let Some(duration) = player.duration()
                && player.position() >= duration - 0.05
            {
                player.seek(0.);
                player.play();
            }
            // `object-fit: cover` within the card.
            if let Some(frame) = player.frame() {
                let (fw, fh) = player.size().unwrap_or((tile.w, tile.h));
                let scale = (tile.w / fw).max(tile.h / fh);
                let (w, h) = (fw * scale, fh * scale);
                let cover = Bounds {
                    origin: crate::images::pt(x + (tile.w - w) / 2., y + (tile.h - h) / 2.),
                    size: gpui_kit::size(px(w as f32), px(h as f32)),
                };
                window.with_content_mask(Some(ContentMask { bounds: thumb }), |window| window.paint_surface(cover, frame));
            }
            more = true;
        }
        if hover == Some(tile.index) {
            window.paint_quad(quad(thumb, px(6.), hsla(0., 0., 1., 0.04), px(0.), transparent_black(), BorderStyle::Solid));
            if grid.magnify {
                magnify = Some(item.clone());
            }
        }
        if is_selected {
            let ring = Bounds {
                origin: point(thumb.origin.x - px(2.5), thumb.origin.y - px(2.5)),
                size: gpui_kit::size(thumb.size.width + px(5.), thumb.size.height + px(5.)),
            };
            window.paint_quad(quad(ring, px(8.5), transparent_black(), px(2.5), colors.accent, BorderStyle::Solid));
        }
        // `.library-kind` and `.library-card-rating`.
        if kind != FileKind::Image {
            let label = item.duration.map(library::grid::format_duration).unwrap_or_else(|| item.ext.to_uppercase());
            let line = text_line(&label, 10., FontWeight::SEMIBOLD, gpui_kit::white(), window);
            let badge = Bounds {
                origin: point(thumb.origin.x + px(6.), thumb.origin.y + thumb.size.height - px(21.)),
                size: gpui_kit::size(line.width + px(12.), px(15.)),
            };
            window.paint_quad(quad(badge, px(4.), hsla(0., 0., 0., 0.62), px(0.), transparent_black(), BorderStyle::Solid));
            let _ = line.paint(point(badge.origin.x + px(6.), badge.origin.y + px(1.)), px(13.), TextAlign::Left, None, window, cx);
        }
        if let Some(rating) = item.rating {
            let line = text_line(&"★".repeat(rating as usize), 10., FontWeight::NORMAL, hsla(43. / 360., 0.85, 0.66, 1.), window);
            let badge = Bounds {
                origin: point(thumb.origin.x + thumb.size.width - line.width - px(16.), thumb.origin.y + thumb.size.height - px(20.)),
                size: gpui_kit::size(line.width + px(10.), px(14.)),
            };
            window.paint_quad(quad(badge, px(4.), hsla(0., 0., 0., 0.55), px(0.), transparent_black(), BorderStyle::Solid));
            let _ = line.paint(point(badge.origin.x + px(5.), badge.origin.y + px(1.)), px(12.), TextAlign::Left, None, window, cx);
        }
        if label_height > 0. {
            let name_color = if is_selected { colors.foreground } else { colors.muted_foreground };
            let name = fitted(&item.name, 12., FontWeight::NORMAL, name_color, tile.w as f32 - 4., window);
            let _ = name.paint(crate::images::pt(x + 2., y + tile.h + 4.), px(15.), TextAlign::Left, None, window, cx);
            let detail = match (item.w, item.h) {
                (Some(w), Some(h)) => format!("{w} × {h}"),
                _ => item.ext.to_uppercase(),
            };
            let detail = fitted(&detail, 10., FontWeight::NORMAL, colors.muted_foreground.opacity(0.75), tile.w as f32 - 4., window);
            let _ = detail.paint(crate::images::pt(x + 2., y + tile.h + 19.), px(13.), TextAlign::Left, None, window, cx);
        }
    }
    if let Some(band) = &grid.band {
        let (x0, x1) = (band.start.0.min(band.end.0), band.start.0.max(band.end.0));
        let (y0, y1) = (band.start.1.min(band.end.1), band.start.1.max(band.end.1));
        let rect = Bounds {
            origin: crate::images::pt(origin.0 + x0, origin.1 + y0),
            size: gpui_kit::size(px((x1 - x0) as f32), px((y1 - y0) as f32)),
        };
        window.paint_quad(quad(rect, px(0.), colors.accent.opacity(0.12), px(1.), colors.accent, BorderStyle::Solid));
    }
    // A thin scrollbar while the content overflows.
    let content = grid.content_height();
    if content > height + 1. {
        let track = height - 8.;
        let thumb_h = (track * height / content).max(24.);
        let top = 4. + (track - thumb_h) * grid.scroll / (content - height);
        let bar = Bounds {
            origin: crate::images::pt(f64::from(bounds.origin.x + bounds.size.width) - 9., f64::from(bounds.origin.y) + top),
            size: gpui_kit::size(px(6.), px(thumb_h as f32)),
        };
        window.paint_quad(quad(bar, px(3.), colors.scrollbar, px(0.), transparent_black(), BorderStyle::Solid));
    }
    // Hold Z: the card under the pointer, magnified over the grid.
    if let Some(item) = magnify
        && let Thumb::Ready { texture, size, .. } = service().get(&vault.join(item_path(&item.src)), &item_path(&item.src), 1024)
    {
        let width = (bounds.size.width * 0.7).min(px(560.));
        let (tw, th) = (size.0.max(1) as f32, size.1.max(1) as f32);
        let height_px = (width * th / tw).min(bounds.size.height - px(40.));
        let width = height_px * tw / th;
        let frame = Bounds {
            origin: point(
                bounds.origin.x + (bounds.size.width - width) / 2. - px(4.),
                bounds.origin.y + (bounds.size.height - height_px) / 2. - px(4.),
            ),
            size: gpui_kit::size(width + px(8.), height_px + px(8.)),
        };
        window.paint_quad(quad(frame, px(10.), colors.surface, px(0.), transparent_black(), BorderStyle::Solid));
        let inner = Bounds { origin: point(frame.origin.x + px(4.), frame.origin.y + px(4.)), size: gpui_kit::size(width, height_px) };
        more |= !paint_thumb(&texture, size, inner, true, px(7.), grid.owner, window, cx);
    }
    more
}
