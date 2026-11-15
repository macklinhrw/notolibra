//! Link hints, as Vimium labels them: the browser's `f` and the graph's.

/// Vimium's hint characters (home row first).
pub const HINT_CHARS: &str = "sadfjklewcmpgh";

/// `n` labels of one length from [`HINT_CHARS`], so none begins another.
pub fn hint_labels(n: usize) -> Vec<String> {
    let chars: Vec<char> = HINT_CHARS.chars().collect();
    let mut length = 1;
    while chars.len().pow(length as u32) < n {
        length += 1;
    }
    (0..n)
        .map(|mut i| {
            let mut label = vec![chars[0]; length];
            for slot in label.iter_mut().rev() {
                *slot = chars[i % chars.len()];
                i /= chars.len();
            }
            label.into_iter().collect()
        })
        .collect()
}

// ---- hints over native views --------------------------------------------

use gpui_kit::*;

/// What choosing a hint does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HintAction {
    /// A press and release here, as a click (a button, a row, a tab, a
    /// link in drawn text, a graph's node).
    Click(Point<Pixels>),
    /// Focus this element (a field, an editor), its caret where it was.
    Focus(FocusId),
}

#[derive(Clone, Debug)]
pub struct NativeHint {
    pub label: String,
    pub bounds: Bounds<Pixels>,
    pub action: HintAction,
    /// Where its label goes: the target's top left, or its middle when
    /// something else covers that corner (a drawer over half a row).
    pub at: Point<Pixels>,
}

/// What a key did to hints showing.
#[derive(Debug, PartialEq)]
pub enum HintKey {
    /// A letter narrowed them (or ⌫ took one back).
    Narrowed,
    /// The last letter of a label: do this.
    Chosen(HintAction),
    /// Escape, a letter no label has, or any other key.
    Cancelled,
}

/// Vimium's link hints over a native view (gpui elements, not a page):
/// every element in it that takes a click or the focus and that a click
/// would reach, from gpui-fast's hinted hitboxes (`Window::hint_targets`),
/// plus targets the view adds itself (links in drawn text, a graph's nodes).
/// Labels come from [`hint_labels`], so they read as the browser's do.
#[derive(Clone, Debug, Default)]
pub struct NativeHints {
    pub items: Vec<NativeHint>,
    pub typed: String,
}

/// At most this many hints, the nearest the top (as the browser's).
const MAX_HINTS: usize = 300;

impl NativeHints {
    /// The hints over `within` (window coordinates), with `extra` targets
    /// the view knows of; `None` when there is nothing to hint.
    pub fn collect(window: &Window, within: Bounds<Pixels>, extra: Vec<(Bounds<Pixels>, HintAction)>) -> Option<NativeHints> {
        let mut corners: Vec<Bounds<Pixels>> = extra.iter().map(|(b, _)| *b).collect();
        let found: Vec<(Bounds<Pixels>, HintAction)> = window
            .hint_targets(within)
            .into_iter()
            .map(|(bounds, hint, corner)| {
                if corner {
                    corners.push(bounds);
                }
                let action = match hint {
                    HitboxHint::Click => HintAction::Click(bounds.center()),
                    HitboxHint::Focus(id) => HintAction::Focus(id),
                };
                (bounds, action)
            })
            .chain(extra)
            .collect();
        let mut targets = prune(found, within);
        targets
            .sort_by(|a, b| (a.0.origin.y, a.0.origin.x).partial_cmp(&(b.0.origin.y, b.0.origin.x)).unwrap_or(std::cmp::Ordering::Equal));
        targets.truncate(MAX_HINTS);
        if targets.is_empty() {
            return None;
        }
        let labels = hint_labels(targets.len());
        // A label goes at its target's top left, or in its middle when something covers that corner.
        let label_at =
            |bounds: Bounds<Pixels>| if corners.contains(&bounds) { bounds.origin } else { bounds.center() - point(px(8.), px(8.)) };
        Some(NativeHints {
            items: targets
                .into_iter()
                .zip(labels)
                .map(|((bounds, action), label)| NativeHint { label, at: label_at(bounds), bounds, action })
                .collect(),
            typed: String::new(),
        })
    }

    /// A key while the hints show (`key` as gpui names it: `a`, `escape`,
    /// `backspace`).
    pub fn key(&mut self, key: &str) -> HintKey {
        if key == "backspace" {
            self.typed.pop();
            return HintKey::Narrowed;
        }
        let Some(ch) = key.chars().next().filter(|_| key.chars().count() == 1).map(|c| c.to_ascii_lowercase()) else {
            return HintKey::Cancelled;
        };
        let typed = format!("{}{ch}", self.typed);
        let matching: Vec<&NativeHint> = self.items.iter().filter(|h| h.label.starts_with(&typed)).collect();
        match matching.as_slice() {
            [] => HintKey::Cancelled,
            [one] if one.label == typed => HintKey::Chosen(one.action),
            _ => {
                self.typed = typed;
                HintKey::Narrowed
            }
        }
    }

    /// The labels, drawn over the view on the floating material, each at
    /// its target's top left; `within` is the view's bounds.
    pub fn render(&self, within: Bounds<Pixels>, cx: &App) -> AnyElement {
        let c = ui::colors(cx);
        let typed = self.typed.len();
        let labels = self.items.iter().filter(|h| h.label.starts_with(&self.typed)).map(|hint| {
            // The floating material's look without `floating_surface`'s
            // occlusion: a label must never take the press its hint sends.
            let tag = div()
                .bg(c.floating())
                .border_1()
                .border_color(c.floating_edge())
                .rounded(px(4.))
                .px(px(4.))
                .py(px(1.))
                .font_family(ui::MONO)
                .text_size(px(11.))
                .line_height(px(14.))
                .flex()
                .child(div().text_color(c.muted_foreground).child(hint.label[..typed].to_uppercase()))
                .child(div().text_color(c.foreground).font_weight(FontWeight::SEMIBOLD).child(hint.label[typed..].to_uppercase()));
            let at = hint.at - within.origin;
            div().absolute().left(at.x).top(at.y).child(ui::floating(tag, px(4.)))
        });
        let layer = div().relative().w(within.size.width).h(within.size.height).overflow_hidden().children(labels);
        deferred(anchored().position(within.origin).child(layer)).with_priority(2).into_any_element()
    }
}

/// Drops what would only clutter: a focus target holding other targets
/// (a pane, a card that tracks focus around its controls), and the outer
/// of two click targets that are one control (a row's button filling it).
fn prune(found: Vec<(Bounds<Pixels>, HintAction)>, within: Bounds<Pixels>) -> Vec<(Bounds<Pixels>, HintAction)> {
    let shapes: Vec<(Bounds<Pixels>, bool)> = found.iter().map(|(b, a)| (*b, matches!(a, HintAction::Focus(_)))).collect();
    let keep = kept(&shapes, within);
    found.into_iter().enumerate().filter(|(i, _)| keep.contains(i)).map(|(_, t)| t).collect()
}

/// The indices [`prune`] keeps, of targets given as their bounds and
/// whether each is a focus target.
fn kept(found: &[(Bounds<Pixels>, bool)], within: Bounds<Pixels>) -> Vec<usize> {
    let holds = |outer: &Bounds<Pixels>, inner: &Bounds<Pixels>| {
        let slack = px(1.);
        inner.origin.x >= outer.origin.x - slack
            && inner.origin.y >= outer.origin.y - slack
            && inner.bottom_right().x <= outer.bottom_right().x + slack
            && inner.bottom_right().y <= outer.bottom_right().y + slack
    };
    let area = |b: &Bounds<Pixels>| f32::from(b.size.width) * f32::from(b.size.height);
    (0..found.len())
        .filter(|&i| {
            let (bounds, focus) = &found[i];
            let mut others = found.iter().enumerate().filter(|(j, _)| *j != i);
            let drop = if *focus {
                // Two elements tracking focus over one box (an input's wrapper and the input): the inner, drawn later.
                *bounds == within || others.any(|(j, (b, f))| holds(bounds, b) && (b != bounds || (*f && j > i)))
            } else {
                others.any(|(j, (b, f))| !f && holds(bounds, b) && area(b) >= 0.8 * area(bounds) && (!holds(b, bounds) || j > i))
            };
            !drop
        })
        .collect()
}

/// Presses and releases at `at`, as a click there, without moving the
/// pointer (gpui-fast's `dispatch_events_in_place`).
pub fn click(at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let down =
        MouseDownEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false };
    let up = MouseUpEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1 };
    window.dispatch_events_in_place(vec![PlatformInput::MouseDown(down), PlatformInput::MouseUp(up)], cx);
}

/// Does what a chosen hint says.
pub fn activate(action: HintAction, window: &mut Window, cx: &mut App) {
    match action {
        HintAction::Click(at) => click(at, window, cx),
        HintAction::Focus(id) => window.focus_id(id, cx),
    }
}

/// Scrolls whatever scrolls under `at` by `delta` (positive `y` shows
/// what is further down), as the wheel would, without moving the pointer.
pub fn scroll(at: Point<Pixels>, delta: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let event = ScrollWheelEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(-delta.x, -delta.y)),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
    };
    window.dispatch_events_in_place(vec![PlatformInput::ScrollWheel(event)], cx);
}

#[cfg(test)]
mod native_tests {
    use super::{HintAction, HintKey, NativeHint, NativeHints, hint_labels, kept};
    use gpui_kit::{Bounds, Pixels, point, px, size};

    fn b(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    #[test]
    fn pruning_keeps_controls_and_drops_containers_and_doubles() {
        let pane = b(0., 0., 800., 600.);
        let row = b(10., 10., 300., 40.);
        let fills_row = b(10.5, 10.5, 299., 39.);
        let small = b(250., 20., 30., 20.);
        let editor = b(10., 100., 400., 120.);
        let card = b(0., 300., 400., 200.);
        let in_card = b(20., 320., 60., 24.);
        let twin = b(20., 320., 60., 24.);
        let field = b(500., 100., 200., 40.);
        let found = vec![
            (pane, true),
            (row, false),
            (fills_row, false),
            (small, false),
            (editor, true),
            (card, true),
            (in_card, false),
            (twin, false),
            (field, true),
            (field, true),
        ];
        // The pane and the card hold controls; the row is the button filling it; two of one control or field keep the last.
        assert_eq!(kept(&found, pane), vec![2, 3, 4, 7, 9]);
    }

    #[test]
    fn keys_narrow_choose_and_cancel() {
        let items = hint_labels(20)
            .into_iter()
            .enumerate()
            .map(|(i, label)| NativeHint {
                label,
                bounds: b(0., i as f32 * 10., 10., 10.),
                action: HintAction::Click(point(px(1.), px(i as f32))),
                at: point(px(0.), px(0.)),
            })
            .collect();
        let mut hints = NativeHints { items, typed: String::new() };
        assert_eq!(hints.key("s"), HintKey::Narrowed);
        assert_eq!(hints.key("backspace"), HintKey::Narrowed);
        assert_eq!(hints.typed, "");
        assert_eq!(hints.key("a"), HintKey::Narrowed);
        let label = hints.items.iter().find(|h| h.label.starts_with('a')).unwrap().clone();
        assert_eq!(hints.key(&label.label[1..2]), HintKey::Chosen(label.action));
        let mut again = NativeHints { items: hints.items.clone(), typed: String::new() };
        assert_eq!(again.key("z"), HintKey::Cancelled);
        assert_eq!(again.key("escape"), HintKey::Cancelled);
    }
}
