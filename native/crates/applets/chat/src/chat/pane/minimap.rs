//! The timeline's minimap (T3 Code's `TimelineMinimap` at upstream
//! 3b95e7831): a rail in the left gutter with a short strip for each
//! message you sent, those on screen drawn bright. Hovering widens the
//! strip under the pointer and its neighbours and previews that turn (your
//! words, the reply's first lines); a click goes to it. (Chevrons above and below,
//! stepping turn by turn, were removed October 30, 2026: T3 Code has none.) It shows whenever the gutter
//! has room (48 px), else on hover. Its own view: scrolling redraws it
//! alone, and its strips are painted together.

use super::*;

/// A turn: the row of your message, your words and the reply's start.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Item {
    pub row: usize,
    pub user: SharedString,
    pub reply: Option<SharedString>,
}

/// T3's numbers: 8 px between strips, at least two turns, a 48 px gutter
/// to show it always, and 18rem of the window kept free above and below.
const SPACING: f32 = 8.;
const MIN_ITEMS: usize = 2;
pub const PERSISTENT_GUTTER: f32 = 48.;
const RAIL_WIDTH: f32 = 72.;
const STRIP: f32 = 24.;

pub struct Minimap {
    list: ListState,
    pane: WeakEntity<ChatPane>,
    items: Vec<Item>,
    hovered: Option<usize>,
    /// Shown without hovering (the gutter is wide enough).
    pub persistent: bool,
    /// Where the rail was last drawn (window coordinates).
    rail: Rc<Cell<Bounds<Pixels>>>,
}

impl Minimap {
    pub(super) fn new(list: ListState, pane: WeakEntity<ChatPane>) -> Minimap {
        Minimap { list, pane, items: Vec::new(), hovered: None, persistent: false, rail: Default::default() }
    }

    pub(super) fn set_items(&mut self, items: Vec<Item>, cx: &mut Context<Self>) {
        if items != self.items {
            self.items = items;
            self.hovered = None;
            cx.notify();
        }
    }

    pub fn item_count(&self) -> usize {
        self.items.len()
    }

    /// Turn `index`'s row, and a hover shown over it (for the checks).
    pub fn row_of(&self, index: usize) -> Option<usize> {
        self.items.get(index).map(|i| i.row)
    }

    pub fn hover_for_test(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        self.hovered = index;
        cx.notify();
    }

    /// Goes to turn `index`: its message at the top of the timeline.
    pub fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(item) = self.items.get(index) else { return };
        self.list.set_follow_mode(FollowMode::Normal);
        self.list.scroll_to(gpui_kit::ListOffset { item_ix: item.row, offset_in_item: px(0.) });
        let _ = self.pane.update(cx, |pane, cx| pane.left_end(cx));
        cx.notify();
    }

    /// The turns whose messages are on screen.
    fn in_view(&self) -> Vec<bool> {
        let top = self.list.logical_scroll_top().item_ix;
        let mut shown = vec![false; self.items.len()];
        for (index, item) in self.items.iter().enumerate() {
            if item.row < top {
                continue;
            }
            if self.list.item_is_below_viewport(item.row).unwrap_or(true) {
                break;
            }
            shown[index] = !self.list.item_is_above_viewport(item.row).unwrap_or(true);
        }
        shown
    }

    /// The rail's height at its natural spacing (the layout caps it at the
    /// timeline's height less 288 px, at least 40).
    fn natural_height(&self) -> f32 {
        (self.items.len().saturating_sub(1) as f32 * SPACING).max(1.)
    }

    /// The rail's height as last laid out.
    fn rail_height(&self) -> f32 {
        let laid = f32::from(self.rail.get().size.height);
        if laid > 0. { laid } else { self.natural_height() }
    }

    fn index_at(&self, y: f32) -> Option<usize> {
        let n = self.items.len();
        if n == 0 {
            return None;
        }
        let height = self.rail_height();
        Some(((y / height).clamp(0., 1.) * (n - 1) as f32).round() as usize)
    }
}

impl Render for Minimap {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let n = self.items.len();
        if n < MIN_ITEMS {
            return div().into_any_element();
        }
        let pal = *::ui::colors(cx);
        let height = self.rail_height();
        let shown = self.in_view();
        let hovered = self.hovered;
        // Fractions of the rail's height: placed at paint, at the height it was laid out to.
        let strips: Vec<(f32, f32, Hsla)> = (0..n)
            .map(|index| {
                let y = if n > 1 { index as f32 / (n - 1) as f32 } else { 0. };
                let distance = hovered.map(|h| h.abs_diff(index));
                let scale = match distance {
                    Some(0) => 1.,
                    Some(1) => 0.667,
                    Some(2) => 0.417,
                    _ => 0.333,
                };
                let color = if shown[index] {
                    pal.foreground.opacity(0.9)
                } else if distance == Some(0) {
                    pal.muted_foreground.opacity(0.75)
                } else {
                    pal.muted_foreground.opacity(0.35)
                };
                (y, STRIP * scale, color)
            })
            .collect();
        let paint = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                for (y, width, color) in &strips {
                    let origin = point(bounds.left(), bounds.top() + bounds.size.height * *y - px(1.));
                    window.paint_quad(fill(Bounds::new(origin, size(px(*width), px(2.))), *color).corner_radii(px(1.)));
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let preview = hovered.and_then(|h| self.items.get(h).cloned().map(|item| (h, item))).map(|(index, item)| {
            let y = if n > 1 { index as f32 / (n - 1) as f32 * height } else { 0. };
            // The card's top, middle or foot at the strip, as T3 places it.
            let card_top = if index == 0 {
                y
            } else if index + 1 == n {
                y - 84.
            } else {
                y - 42.
            };
            ::ui::floating_surface(&pal)
                .absolute()
                .left(px(32.))
                .top(px(card_top))
                .w(px(320.))
                .p(px(12.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_style(::ui::Type::Body)
                        .font_weight(FontWeight::MEDIUM)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(item.user.clone()),
                )
                .when_some(item.reply.clone(), |d, reply| {
                    d.child(
                        div().max_h(px(60.)).overflow_hidden().text_style(::ui::Type::Body).text_color(pal.muted_foreground).child(reply),
                    )
                })
        });
        let visible = self.persistent || hovered.is_some();
        // Centred in the timeline's height, by layout (no measured height to lag behind).
        div()
            .id("chat-minimap")
            .relative()
            .w(px(RAIL_WIDTH))
            .h_full()
            .py(px(144.))
            .flex()
            .flex_col()
            .justify_center()
            .opacity(if visible { 1. } else { 0. })
            .hover(|s| s.opacity(1.))
            .child(
                div()
                    .id("chat-minimap-rail")
                    .relative()
                    .ml(px(12.))
                    .w(px(STRIP + 8.))
                    .h(px(self.natural_height()))
                    .max_h_full()
                    .min_h(px(40.))
                    .flex_none()
                    .cursor_pointer()
                    .child(div().absolute().left(px(12.)).top_0().bottom_0().w(px(1.)).bg(pal.border.opacity(0.15)))
                    .child(::ui::measure(self.rail.clone()))
                    .child(paint)
                    .children(preview)
                    .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                        let index = this.index_at(f32::from(event.position.y - this.rail.get().top()));
                        if this.hovered != index {
                            this.hovered = index;
                            cx.notify_visual();
                        }
                    }))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        if !*hovered && this.hovered.is_some() {
                            this.hovered = None;
                            cx.notify_visual();
                        }
                    }))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        if let Some(index) = this.hovered {
                            this.select(index, cx);
                        }
                    })),
            )
            .into_any_element()
    }
}
