//! Settings → Ribbon (`src/ribbon/RibbonSettings.tsx`, `ribbon.css`), as the
//! spec's last word on it has it (docs/product-design.md 0.2.165–0.2.167
//! and the icon-drag anchoring of September 25, 2026): a narrow preview of
//! the ribbon on the left, top to bottom with its flexible space, beside the
//! Available applets on the right, in their fixed catalog order.
//!
//! - **Dragging** (a 5px pickup): one icon follows the pointer, centred
//!   under it, drawn above the dialog. Over the preview, an empty filled
//!   slot moves through it and the others make room; over the collection,
//!   the action leaves the preview (the collection itself never reorders).
//!   Dropping in either commits once; Escape, the window losing focus or a
//!   release outside both rolls back without saving. A long preview scrolls
//!   while the pointer stays near its top or foot.
//! - **Selecting** an icon names it, with Add to ribbon / Remove from
//!   ribbon; tooltips name every icon.
//! - **Keys** (the builder has focus once an icon is clicked): ← → ↑ ↓,
//!   Tab and ⇧Tab move between icons; ⌥ with an arrow moves a ribbon icon
//!   past its neighbour; Delete or Backspace adds or removes; Return or
//!   Space selects.
//! - **Search** (the dialog's field) keeps only matching icons in both
//!   regions; moves keep the others where they are.
//! - **Reset ribbon** restores the native default (Macklin's layout).
//! - Actions the native app doesn't have yet stay here, dimmed, marked "not
//!   in the native app yet": the layout is shared with the Electron app.
//!
//! Each change is saved at once through `note_model::settings::set_ribbon`;
//! the dialog's footer reports it ([`BuilderEvent`]).
//!
//! The same builder arranges the pane header's drawer (Settings → Pane
//! drawer, `workspace::floats`; Macklin, October 27, 2026: "add in settings
//! to configure what buttons are there, similar to the ribbon configuration
//! settings"): each list is a [`Catalog`], its items, words and storage.

use super::items;
use gpui_kit::{prelude::FluentBuilder as _, *};
use note_model::palette::ThemeId;
use note_model::ribbon::{self as model, RIBBON_IDS, RibbonEntry, SPACE};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;
use ui::StyledExt as _;

/// `.ribbon-builder`: the preview's column and its tray.
const BAR_COLUMN: f32 = 68.;
const BAR_HEIGHT: f32 = 440.;
const BAR_PAD: f32 = 12.;
const BAR_GAP: f32 = 4.;
const BAR_ITEM: [f32; 2] = [34., 28.];
const BAR_SPACE: f32 = 64.;
/// `.ribbon-applet-collection` tiles.
const TILE: [f32; 2] = [76., 78.];
const PICKUP: f32 = 5.;
const EDGE: f32 = 28.;

/// One list the builder arranges: its items, its words, and where it lives.
pub struct Catalog {
    /// Element ids and logs (`ribbon-settings-bar`, `ribbon settings: …`).
    pub key: &'static str,
    /// The collection's fixed order.
    pub ids: &'static [&'static str],
    pub item: fn(&str) -> Option<CatalogItem>,
    /// The saved arrangement, completed.
    pub load: fn(&App) -> Vec<RibbonEntry>,
    pub save: fn(&[RibbonEntry], &mut App) -> Result<(), String>,
    pub default: fn() -> Vec<RibbonEntry>,
    /// The known entries of `layout` matching a search.
    pub matching: fn(&[RibbonEntry], &str) -> Vec<RibbonEntry>,
    pub bar_height: f32,
    pub text: Text,
}

#[derive(Clone, Copy)]
pub struct CatalogItem {
    pub icon: &'static str,
    pub label: &'static str,
    /// The native app has it (others are dimmed, kept for the Electron app).
    pub native: bool,
}

/// A catalog's words.
pub struct Text {
    pub bar: &'static str,
    pub collection: &'static str,
    pub help: &'static str,
    pub drop_here: &'static str,
    pub all_in_bar: &'static str,
    pub select: &'static str,
    pub add: &'static str,
    pub remove: &'static str,
    pub keyboard: &'static str,
    pub reset: &'static str,
    pub reset_help: &'static str,
}

/// Settings → Ribbon.
pub static RIBBON: Catalog = Catalog {
    key: "ribbon",
    ids: &RIBBON_IDS,
    item: |id| items::get(id).map(|item| CatalogItem { icon: item.icon, label: items::label(id), native: item.native }),
    load: |cx| super::Ribbon::layout(cx),
    save: |next, cx| crate::appearance::save_with(|old| note_model::settings::set_ribbon(old, next), cx),
    default: model::default_ribbon,
    matching: model::matching,
    bar_height: BAR_HEIGHT,
    text: Text {
        bar: "Ribbon",
        collection: "Available applets",
        help: "Drag applets onto your ribbon to add them. Rearrange them on the bar, or drag them back to the collection to remove them.",
        drop_here: "Drop applets here to add them",
        all_in_bar: "All applets are on your ribbon. Drag one here to remove it.",
        select: "Select an applet to see its name and add or remove it. Flexible space separates the bottom controls.",
        add: "Add to ribbon",
        remove: "Remove from ribbon",
        keyboard: "Keyboard: click an icon, then the arrow keys or Tab move between icons, Alt + arrow keys reorder ribbon items, Delete adds or removes.",
        reset: "Reset ribbon",
        reset_help: "Restore the original order and visible items.",
    },
};

/// A save's outcome, for the dialog's footer.
pub enum BuilderEvent {
    Saved(Result<(), String>),
}

impl EventEmitter<BuilderEvent> for RibbonBuilder {}

struct Gesture {
    id: String,
    start: Point<Pixels>,
}

struct Drag {
    id: String,
    original: Vec<RibbonEntry>,
    preview: Vec<RibbonEntry>,
    pointer: Point<Pixels>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Region {
    Bar,
    Collection,
}

pub struct RibbonBuilder {
    catalog: &'static Catalog,
    focus: FocusHandle,
    query: String,
    selected: Option<String>,
    focused: Option<String>,
    keyboard: bool,
    gesture: Option<Gesture>,
    drag: Option<Drag>,
    suppress_click: bool,
    /// Each icon's bounds at the last paint, by id (window coordinates).
    tiles: Rc<RefCell<HashMap<String, (Region, Bounds<Pixels>)>>>,
    bar: Rc<Cell<Bounds<Pixels>>>,
    collection: Rc<Cell<Bounds<Pixels>>>,
    bar_scroll: f32,
    edge_scroll: Option<Task<()>>,
    hovered: Option<String>,
    /// The Add/Remove and Reset buttons' bounds at the last paint, for checks.
    buttons: Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>,
    _subscriptions: Vec<Subscription>,
}

impl RibbonBuilder {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self::with(&RIBBON, cx)
    }

    /// A builder for `catalog`'s list.
    pub fn with(catalog: &'static Catalog, cx: &mut Context<Self>) -> Self {
        let me = cx.entity().downgrade();
        let escape = cx.intercept_keystrokes(move |event, _, cx| {
            if event.keystroke.key == "escape" {
                let _ = me.update(cx, |this, cx| {
                    if this.gesture.is_some() || this.drag.is_some() {
                        this.cancel(cx);
                        cx.stop_propagation();
                    }
                });
            }
        });
        let appearance = cx.observe_global::<crate::appearance::Appearance>(|this: &mut RibbonBuilder, cx| {
            // A layout changed elsewhere ends a preview.
            if this.drag.is_some() {
                this.cancel(cx);
            }
            cx.notify();
        });
        RibbonBuilder {
            catalog,
            focus: cx.focus_handle(),
            query: String::new(),
            selected: None,
            focused: None,
            keyboard: false,
            gesture: None,
            drag: None,
            suppress_click: false,
            tiles: Rc::default(),
            bar: Rc::default(),
            collection: Rc::default(),
            bar_scroll: 0.,
            edge_scroll: None,
            hovered: None,
            buttons: Rc::default(),
            _subscriptions: vec![escape, appearance],
        }
    }

    /// The dialog's search (`query`); a change ends a drag.
    pub fn set_query(&mut self, query: &str, cx: &mut Context<Self>) {
        if self.query != query {
            self.query = query.to_owned();
            self.cancel(cx);
        }
    }

    fn layout(&self, cx: &App) -> Vec<RibbonEntry> {
        (self.catalog.load)(cx)
    }

    /// The arrangement shown: a drag's preview, else the saved layout.
    fn shown_layout(&self, cx: &App) -> Vec<RibbonEntry> {
        self.drag.as_ref().map_or_else(|| self.layout(cx), |d| d.preview.clone())
    }

    /// The icons in each region, filtered by the search.
    fn regions(&self, cx: &App) -> (Vec<RibbonEntry>, Vec<RibbonEntry>) {
        let matches = (self.catalog.matching)(&self.shown_layout(cx), &self.query);
        let bar: Vec<RibbonEntry> = matches.iter().filter(|e| e.visible).cloned().collect();
        let mut collection: Vec<RibbonEntry> = matches.into_iter().filter(|e| !e.visible).collect();
        collection.sort_by_key(|e| self.catalog.ids.iter().position(|id| *id == e.id));
        (bar, collection)
    }

    /// How many icons the search finds (the dialog's match count).
    pub fn match_count(catalog: &Catalog, query: &str, cx: &App) -> usize {
        (catalog.matching)(&(catalog.load)(cx), query).len()
    }

    // Saving.

    fn commit(&mut self, next: Vec<RibbonEntry>, focus: Option<String>, cx: &mut Context<Self>) {
        if next == self.layout(cx) {
            return;
        }
        let result = (self.catalog.save)(&next, cx);
        if let Err(error) = &result {
            log::warn!("{} settings: cannot save: {error}", self.catalog.key);
        }
        cx.emit(BuilderEvent::Saved(result));
        if focus.is_some() {
            self.focused = focus;
        }
        cx.notify();
    }

    pub fn set_visible(&mut self, id: &str, visible: bool, cx: &mut Context<Self>) {
        let next = model::set_visible(&self.layout(cx), id, visible);
        self.commit(next, Some(id.to_owned()), cx);
    }

    pub fn reset(&mut self, cx: &mut Context<Self>) {
        log::info!("{} settings: reset", self.catalog.key);
        self.commit((self.catalog.default)(), None, cx);
    }

    // Dragging.

    fn pressed(&mut self, id: &str, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.suppress_click = false;
        window.focus(&self.focus, cx);
        self.keyboard = false;
        self.focused = Some(id.to_owned());
        if event.modifiers.modified() {
            return;
        }
        self.gesture = Some(Gesture { id: id.to_owned(), start: event.position });
        cx.notify();
    }

    fn region_at(&self, at: Point<Pixels>) -> Option<Region> {
        if self.bar.get().contains(&at) {
            Some(Region::Bar)
        } else if self.collection.get().contains(&at) {
            Some(Region::Collection)
        } else {
            None
        }
    }

    fn pointer_moved(&mut self, at: Point<Pixels>, held: bool, cx: &mut Context<Self>) {
        if !held {
            if self.gesture.is_some() || self.drag.is_some() {
                self.cancel(cx);
            }
            return;
        }
        if self.drag.is_none() {
            let Some(gesture) = &self.gesture else { return };
            if f32::from(at.x - gesture.start.x).hypot(f32::from(at.y - gesture.start.y)) < PICKUP {
                return;
            }
            let layout = self.layout(cx);
            log::info!("{} settings: picked up {}", self.catalog.key, gesture.id);
            self.selected = Some(gesture.id.clone());
            self.drag = Some(Drag { id: gesture.id.clone(), original: layout.clone(), preview: layout, pointer: at });
            self.start_edge_scroll(cx);
        }
        if let Some(drag) = &mut self.drag {
            drag.pointer = at;
        }
        if let Some(region) = self.region_at(at) {
            self.preview_drop(region, at);
        }
        cx.notify();
    }

    /// `previewDrop`: where the dragged icon would land at `at`.
    fn preview_drop(&mut self, region: Region, at: Point<Pixels>) {
        let tiles = self.tiles.borrow().clone();
        let matching = self.catalog.matching;
        let Some(drag) = &mut self.drag else { return };
        if region == Region::Collection {
            // The collection is a fixed catalog; dropping here removes.
            drag.preview = drag.original.iter().map(|e| if e.id == drag.id { RibbonEntry::new(&e.id, false) } else { e.clone() }).collect();
            return;
        }
        if let Some((Region::Bar, slot)) = tiles.get(&drag.id)
            && slot.contains(&at)
        {
            return;
        }
        let (bar, _) = {
            let matches = matching(&drag.preview, "");
            let bar: Vec<RibbonEntry> = matches.iter().filter(|e| e.visible).cloned().collect();
            (bar, ())
        };
        let mut rows: Vec<(String, Bounds<Pixels>)> = bar
            .iter()
            .filter(|e| e.id != drag.id)
            .filter_map(|e| tiles.get(&e.id).filter(|(r, _)| *r == Region::Bar).map(|(_, b)| (e.id.clone(), *b)))
            .collect();
        rows.sort_by(|a, b| a.1.top().partial_cmp(&b.1.top()).unwrap_or(std::cmp::Ordering::Equal));
        let before = rows.iter().find(|(_, b)| at.y < b.top() + b.size.height / 2.).map(|(id, _)| id.clone()).or_else(|| {
            // After the last icon shown, ahead of whatever follows it.
            let last = rows.last().map(|(id, _)| id.clone())?;
            let index = drag.preview.iter().position(|e| e.id == last)?;
            drag.preview[index + 1..].iter().find(|e| e.id != drag.id).map(|e| e.id.clone())
        });
        let moved = model::move_item(&drag.preview, &drag.id, before.as_deref());
        drag.preview = moved.into_iter().map(|e| if e.id == drag.id { RibbonEntry::new(&e.id, true) } else { e }).collect();
    }

    fn released(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.gesture = None;
        self.edge_scroll = None;
        let region = self.region_at(at);
        if self.drag.is_some() {
            self.suppress_click = true;
            if let Some(region) = region {
                self.preview_drop(region, at);
            }
        }
        let Some(drag) = self.drag.take() else { return };
        match region {
            Some(_) => {
                log::info!("{} settings: dropped {}", self.catalog.key, drag.id);
                self.commit(drag.preview, Some(drag.id), cx);
            }
            None => log::info!("{} settings: drag of {} cancelled (released outside)", self.catalog.key, drag.id),
        }
        cx.notify();
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            self.suppress_click = true;
            log::info!("{} settings: drag cancelled", self.catalog.key);
        }
        self.gesture = None;
        self.edge_scroll = None;
        cx.notify();
    }

    /// While dragging near the preview's top or foot, it scrolls on.
    fn start_edge_scroll(&mut self, cx: &mut Context<Self>) {
        self.edge_scroll = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(16)).await;
                let Ok(going) = this.update(cx, |this, cx| {
                    let Some(drag) = &this.drag else { return false };
                    let at = drag.pointer;
                    let bar = this.bar.get();
                    if !bar.contains(&at) {
                        return true;
                    }
                    let direction = if at.y < bar.top() + px(EDGE) {
                        -1.
                    } else if at.y > bar.bottom() - px(EDGE) {
                        1.
                    } else {
                        0.
                    };
                    let max = this.bar_max_scroll(cx);
                    let next = (this.bar_scroll + direction * 16. * 0.45).clamp(0., max);
                    if next != this.bar_scroll {
                        this.bar_scroll = next;
                        this.preview_drop(Region::Bar, at);
                        cx.notify();
                    }
                    true
                }) else {
                    break;
                };
                if !going {
                    break;
                }
            }
        }));
    }

    fn bar_max_scroll(&self, cx: &App) -> f32 {
        let (bar, _) = self.regions(cx);
        (bar_place(&bar, self.catalog.bar_height).1 - self.catalog.bar_height).max(0.)
    }

    // Keys.

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let m = keystroke.modifiers;
        let (bar, collection) = self.regions(cx);
        let order: Vec<String> = bar.iter().chain(collection.iter()).map(|e| e.id.clone()).collect();
        if order.is_empty() {
            return;
        }
        let index = self.focused.as_ref().and_then(|id| order.iter().position(|o| o == id));
        let step = |delta: isize| {
            let len = order.len() as isize;
            let at = index.map_or(if delta > 0 { -1 } else { len }, |i| i as isize);
            order[(at + delta).clamp(0, len - 1) as usize].clone()
        };
        let arrow = matches!(keystroke.key.as_str(), "up" | "down" | "left" | "right");
        let handled = if arrow && m.alt {
            if let Some(id) = self.focused.clone()
                && bar.iter().any(|e| e.id == id)
            {
                self.move_by_key(&id, matches!(keystroke.key.as_str(), "up" | "left"), cx);
            }
            true
        } else if arrow && !m.modified() {
            let delta = if matches!(keystroke.key.as_str(), "up" | "left") { -1 } else { 1 };
            self.focused = Some(step(delta));
            self.keyboard = true;
            true
        } else if keystroke.key == "tab" && !m.platform && !m.alt && !m.control {
            self.focused = Some(step(if m.shift { -1 } else { 1 }));
            self.keyboard = true;
            true
        } else if matches!(keystroke.key.as_str(), "delete" | "backspace") {
            if let Some(id) = self.focused.clone() {
                let visible = self.layout(cx).iter().any(|e| e.id == id && e.visible);
                self.set_visible(&id, !visible, cx);
                self.selected = Some(id);
                self.keyboard = true;
            }
            true
        } else if matches!(keystroke.key.as_str(), "enter" | "space") {
            self.selected = self.focused.clone();
            true
        } else {
            false
        };
        if handled {
            cx.stop_propagation();
            cx.notify();
        }
    }

    /// ⌥ and an arrow on a ribbon icon: past its neighbour in the preview
    /// (hidden actions, which the preview doesn't show, keep their places).
    pub fn move_by_key(&mut self, id: &str, up: bool, cx: &mut Context<Self>) {
        let layout = self.layout(cx);
        let item = self.catalog.item;
        let visible: Vec<&RibbonEntry> = layout.iter().filter(|e| e.visible && item(&e.id).is_some()).collect();
        let Some(index) = visible.iter().position(|e| e.id == id) else { return };
        if (up && index == 0) || (!up && index + 1 == visible.len()) {
            return;
        }
        let before = if up { Some(visible[index - 1].id.clone()) } else { visible.get(index + 2).map(|e| e.id.clone()) };
        self.commit(model::move_item(&layout, id, before.as_deref()), Some(id.to_owned()), cx);
    }

    // Verification runs.

    pub fn tile_for_test(&self, id: &str) -> Option<(Region, Bounds<Pixels>)> {
        self.tiles.borrow().get(id).copied()
    }

    pub fn regions_for_test(&self) -> (Bounds<Pixels>, Bounds<Pixels>) {
        (self.bar.get(), self.collection.get())
    }

    pub fn order_for_test(&self, cx: &App) -> (Vec<String>, Vec<String>) {
        let (bar, collection) = self.regions(cx);
        (bar.into_iter().map(|e| e.id).collect(), collection.into_iter().map(|e| e.id).collect())
    }

    pub fn dragging_for_test(&self) -> Option<String> {
        self.drag.as_ref().map(|d| d.id.clone())
    }

    pub fn selected_for_test(&self) -> Option<String> {
        self.selected.clone()
    }

    pub fn button_for_test(&self, name: &str) -> Option<Bounds<Pixels>> {
        self.buttons.borrow().get(name).copied()
    }
}

/// The preview's icons: (id, top, height) inside the tray, and its content height.
fn bar_place(bar: &[RibbonEntry], height: f32) -> (Vec<(String, f32, f32)>, f32) {
    let buttons = bar.iter().filter(|e| e.id != SPACE).count();
    let fixed = BAR_PAD * 2. + buttons as f32 * BAR_ITEM[1] + BAR_GAP * bar.len().saturating_sub(1) as f32;
    let space = (height - fixed).max(BAR_SPACE);
    let mut y = BAR_PAD;
    let mut out = Vec::new();
    for entry in bar {
        let h = if entry.id == SPACE { space } else { BAR_ITEM[1] };
        out.push((entry.id.clone(), y, h));
        y += h + BAR_GAP;
    }
    (out, if bar.is_empty() { BAR_PAD * 2. } else { y - BAR_GAP + BAR_PAD })
}

impl Focusable for RibbonBuilder {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for RibbonBuilder {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        let theme = crate::appearance::settings(cx).theme;
        // The tray is a document's page; Gruvbox's equals its dialog, so the window.
        let bar_fill = if theme == ThemeId::Gruvbox { c.background } else { c.document };
        // The collection: a well a step off the sidebar.
        let collection_fill = ui::theme::mix(c.surface_sunken, c.foreground, 0.03);
        let entity = cx.entity();
        let focused = self.focus.is_focused(window);
        let (bar, collection) = self.regions(cx);
        let dragging = self.drag.as_ref().map(|d| d.id.clone());
        let catalog = self.catalog;
        let (key, text, bar_height) = (catalog.key, &catalog.text, catalog.bar_height);
        let label = |id: &str| (catalog.item)(id).map_or("Unknown action", |i| i.label);
        let shown = |id: &str| (catalog.item)(id).is_some_and(|i| i.native);
        let icon_of = |id: &str| (catalog.item)(id).map_or("circle-question-mark", |i| i.icon);
        self.bar_scroll = self.bar_scroll.clamp(0., (bar_place(&bar, bar_height).1 - bar_height).max(0.));
        self.tiles.borrow_mut().clear();

        let tile_tip = |id: &str| -> SharedString {
            let label = label(id);
            if id == SPACE {
                "Flexible space — separates top and bottom controls".into()
            } else if !shown(id) {
                format!("{label} — not in the native app yet").into()
            } else {
                label.into()
            }
        };

        // The preview.
        let (rows, _) = bar_place(&bar, bar_height);
        let mut tray = div()
            .id(SharedString::from(format!("{key}-settings-bar")))
            .relative()
            .w(px(BAR_COLUMN))
            .h(px(bar_height))
            .rounded(ui::radius::LG)
            .bg(bar_fill)
            .overflow_hidden()
            .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, _, cx| {
                let max = this.bar_max_scroll(cx);
                let dy = match event.delta {
                    ScrollDelta::Pixels(delta) => f32::from(delta.y),
                    ScrollDelta::Lines(delta) => delta.y * 40.,
                };
                if max > 0. {
                    this.bar_scroll = (this.bar_scroll - dy).clamp(0., max);
                    cx.stop_propagation();
                    cx.notify();
                }
            }));
        let bar_bounds = self.bar.clone();
        tray = tray.child(canvas(move |b, _, _| bar_bounds.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full());
        for (id, top, h) in &rows {
            let y = top - self.bar_scroll;
            let left = (BAR_COLUMN - BAR_ITEM[0]) / 2.;
            let slot = dragging.as_deref() == Some(id.as_str());
            let lit = !slot && (self.selected.as_deref() == Some(id.as_str()) || self.hovered.as_deref() == Some(id.as_str()));
            let native = shown(id);
            let icon = icon_of(id);
            let tiles = self.tiles.clone();
            let key = id.clone();
            // The flexible space's icon sits in the middle of its stretch.
            let (box_top, box_h) = if id == SPACE { (y + (h - BAR_ITEM[1]) / 2., BAR_ITEM[1]) } else { (y, *h) };
            tray = tray.child(
                self.tile(id, Region::Bar, cx)
                    .absolute()
                    .left(px(left))
                    .top(px(box_top))
                    .w(px(BAR_ITEM[0]))
                    .h(px(box_h))
                    .rounded(ui::radius::SM)
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(slot || lit, |t| t.bg(c.tool_hover))
                    .when(!slot, |t| {
                        t.child(div().when(!native && id != SPACE, |d| d.opacity(0.45)).child(
                            ui::Icon::new(icon).size(ui::IconSize::Lg).color(if lit { c.tool_hover_foreground } else { c.foreground }),
                        ))
                    })
                    .when(focused && self.keyboard && self.focused.as_deref() == Some(id.as_str()), |t| {
                        t.child(ui::focus::ring(ui::radius::SM, c.ring))
                    })
                    .tooltip({
                        let tip = tile_tip(id);
                        move |w, cx| ::ui::Tip::new(tip.clone()).build(w, cx)
                    })
                    .child(
                        canvas(
                            move |b, _, _| {
                                tiles.borrow_mut().insert(key.clone(), (Region::Bar, b));
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    ),
            );
        }
        if bar.is_empty() {
            tray = tray.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(8.))
                    .text_style(ui::Type::Small)
                    .text_color(c.muted_foreground)
                    .text_center()
                    .child(if self.query.trim().is_empty() { text.drop_here } else { "No matching items" }),
            );
        }

        // The collection.
        let mut tiles_area = div()
            .id(SharedString::from(format!("{key}-settings-collection")))
            .relative()
            .flex()
            .flex_wrap()
            .content_start()
            .gap(px(12.))
            .p(px(16.))
            .min_h(px(bar_height))
            .rounded(ui::radius::LG)
            .bg(collection_fill);
        let collection_bounds = self.collection.clone();
        tiles_area =
            tiles_area.child(canvas(move |b, _, _| collection_bounds.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full());
        for entry in &collection {
            let id = entry.id.clone();
            let slot = dragging.as_deref() == Some(id.as_str());
            let lit = !slot && (self.selected.as_deref() == Some(id.as_str()) || self.hovered.as_deref() == Some(id.as_str()));
            let native = shown(&id);
            let icon = icon_of(&id);
            let tiles = self.tiles.clone();
            let key = id.clone();
            tiles_area = tiles_area.child(
                self.tile(&id, Region::Collection, cx)
                    .relative()
                    .w(px(TILE[0]))
                    .h(px(TILE[1]))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.))
                    .p(px(4.))
                    .rounded(ui::radius::SM)
                    .when(slot, |t| t.bg(c.tool_hover))
                    .when(!native && !slot, |t| t.opacity(0.45))
                    .when(!slot, |t| {
                        t.child(
                            div()
                                .size(px(32.))
                                .flex_none()
                                .rounded(ui::radius::LG)
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(if lit { c.tool_hover } else { c.selected })
                                .child(ui::Icon::new(icon).size(ui::IconSize::Lg).color(c.tool_hover_foreground)),
                        )
                        .child(div().text_style(ui::Type::Caption).text_center().text_color(c.foreground).child(label(&id)))
                    })
                    .when(focused && self.keyboard && self.focused.as_deref() == Some(id.as_str()), |t| {
                        t.child(ui::focus::ring(ui::radius::SM, c.ring))
                    })
                    .tooltip({
                        let tip = tile_tip(&id);
                        move |w, cx| ::ui::Tip::new(tip.clone()).build(w, cx)
                    })
                    .child(
                        canvas(
                            move |b, _, _| {
                                tiles.borrow_mut().insert(key.clone(), (Region::Collection, b));
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    ),
            );
        }
        if collection.is_empty() {
            tiles_area = tiles_area.child(
                div()
                    .self_center()
                    .w_full()
                    .text_style(ui::Type::Small)
                    .text_color(c.muted_foreground)
                    .text_center()
                    .child(if self.query.trim().is_empty() { text.all_in_bar } else { "No matching items" }),
            );
        }

        let heading = |text: &'static str| div().mb(px(10.)).text_style(ui::Type::BodyStrong).child(text);
        let builder = div()
            .mt(px(24.))
            .flex()
            .gap(px(24.))
            .items_start()
            .child(div().flex_none().w(px(BAR_COLUMN)).child(heading(text.bar)).child(tray))
            .child(div().flex_1().min_w_0().child(heading(text.collection)).child(tiles_area));

        // The selection's details.
        let layout = self.layout(cx);
        let selection = self.selected.as_ref().and_then(|id| layout.iter().find(|e| &e.id == id).cloned());
        let details = div()
            .mt(px(20.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .min_h(px(48.))
            .text_style(ui::Type::Body)
            .text_color(c.foreground)
            .map(|d| match &selection {
                Some(entry) => {
                    let note = if entry.id == SPACE {
                        Some("Items after this space sit at the bottom of the ribbon.")
                    } else if !shown(&entry.id) {
                        Some("Not in the native app yet. It keeps its place for the Electron app.")
                    } else {
                        None
                    };
                    let (visible, id) = (entry.visible, entry.id.clone());
                    d.child(div().min_w_0().child(label(&entry.id)).when_some(note, |d, note| {
                        d.child(div().mt(px(4.)).text_style(ui::Type::Caption).text_color(c.muted_foreground).child(note))
                    }))
                    .child(
                        recorded(
                            ui::Button::new(SharedString::from(format!("{key}-settings-visibility")))
                                .icon(if visible { "eye-off" } else { "eye" })
                                .label(if visible { text.remove } else { text.add })
                                .outline()
                                .small(),
                            "visibility",
                            &self.buttons,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| this.set_visible(&id, !visible, cx))),
                    )
                }
                None => d.child(div().min_w_0().text_color(c.foreground).child(text.select)),
            });

        // While an icon is held or dragged, the pointer is followed anywhere in the window.
        let mut root = div()
            .id(SharedString::from(format!("{key}-settings")))
            .key_context("RibbonSettings")
            .track_focus(&self.focus)
            .w_full()
            .flex()
            .flex_col()
            .text_color(c.foreground)
            .font_family(ui::FONT)
            .on_key_down(cx.listener(Self::key_down))
            // `.settings-help`'s 16px foot margin collapses into the builder's 24px.
            .child(div().text_style(ui::Type::Small).text_color(c.muted_foreground).child(text.help))
            .child(builder)
            .child(details)
            .child(div().mt(px(8.)).text_style(ui::Type::Caption).text_color(c.muted_foreground).child(text.keyboard))
            .child(
                div()
                    .mt(px(24.))
                    .pt(px(20.))
                    .border_t_1()
                    .border_color(c.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.))
                    .text_style(ui::Type::Small)
                    .text_color(c.muted_foreground)
                    .child(text.reset_help)
                    .child(
                        recorded(
                            ui::Button::new(SharedString::from(format!("{key}-settings-reset")))
                                .icon("rotate-ccw")
                                .label(text.reset)
                                .outline()
                                .small(),
                            "reset",
                            &self.buttons,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.reset(cx))),
                    ),
            )
            .when(dragging.is_some(), |r| r.cursor(CursorStyle::ClosedHand));
        if self.gesture.is_some() || self.drag.is_some() {
            let listener = entity.clone();
            root = root.child(
                canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        let moved = listener.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture {
                                moved.update(cx, |this, cx| {
                                    this.pointer_moved(event.position, event.pressed_button == Some(MouseButton::Left), cx)
                                });
                            }
                        });
                        let released = listener.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                                released.update(cx, |this, cx| this.released(event.position, cx));
                            }
                        });
                    },
                )
                .absolute()
                .size_0(),
            );
        }
        // The dragged icon, centred under the pointer, in the dialog's top layer.
        if let Some(drag) = &self.drag
            && let Some(item) = (catalog.item)(&drag.id)
        {
            let at = drag.pointer - point(px(BAR_ITEM[0] / 2.), px(16.));
            root = root.child(
                deferred(
                    anchored().position(at).child(
                        div()
                            .relative()
                            .w(px(34.))
                            .h(px(32.))
                            .rounded(ui::radius::SM)
                            .bg(c.tool_hover)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(ui::declared_floating())
                            .child(ui::Icon::new(item.icon).size(ui::IconSize::Lg).color(c.tool_hover_foreground)),
                    ),
                )
                .with_priority(5),
            );
        }
        root
    }
}

impl RibbonBuilder {
    /// An icon's interactive box (press, click, hover) in either region.
    fn tile(&self, id: &str, region: Region, cx: &mut Context<Self>) -> Stateful<Div> {
        let key = id.to_owned();
        div()
            .id(SharedString::from(format!("{}-setting-{id}-{region:?}", self.catalog.key)))
            .cursor(CursorStyle::OpenHand)
            .on_hover(cx.listener({
                let key = key.clone();
                move |this, hovered: &bool, _, cx| {
                    if *hovered {
                        this.hovered = Some(key.clone());
                    } else if this.hovered.as_deref() == Some(key.as_str()) {
                        this.hovered = None;
                    }
                    cx.notify_visual();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener({
                    let key = key.clone();
                    move |this, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.pressed(&key, event, window, cx);
                    }
                }),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if std::mem::take(&mut this.suppress_click) {
                    return;
                }
                this.selected = Some(key.clone());
                cx.notify();
            }))
    }
}

/// A button whose bounds are kept for checks.
fn recorded<B: ParentElement + Styled>(button: B, name: &'static str, buttons: &Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>) -> B {
    let buttons = buttons.clone();
    button.relative().child(
        canvas(
            move |b, _, _| {
                buttons.borrow_mut().insert(name, b);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full(),
    )
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would shadow the standard one.
    use super::{BAR_HEIGHT, RibbonEntry, bar_place};

    #[test]
    fn the_preview_separates_its_groups() {
        let bar: Vec<RibbonEntry> = ["a", "space", "b"].iter().map(|id| RibbonEntry::new(id, true)).collect();
        let (rows, content) = bar_place(&bar, BAR_HEIGHT);
        assert_eq!(rows[0].1, 12.);
        assert_eq!(rows[2].1 + rows[2].2, BAR_HEIGHT - 12.);
        assert!(rows[1].2 >= 64.);
        assert_eq!(content, BAR_HEIGHT);
    }
}
