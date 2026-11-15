//! Find on an explainer (⌘F): a small bar at the page's top right, as the
//! code editor's. It finds the query in the page's selectable text (prose,
//! captions, tables, listings, figures' readouts and panels), ignoring
//! case; every match is marked, the current one more strongly, and Enter
//! and ⇧Enter (or the arrows) step through them, scrolling each into view.
//! Escape closes it and gives the page back its focus.

use ::ui::{InputEvent, InputState};
use gpui_kit::*;
use ui::StyledExt as _;

use crate::learn::pane::LearnPane;

actions!(learn_explainer_find, [FindInExplainer]);

/// The bar's state while it's open.
pub struct Find {
    pub input: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

/// Where `query` occurs in `text`, ignoring case: byte ranges of `text`.
pub fn occurrences(text: &str, query: &str) -> Vec<(usize, usize)> {
    let needle: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    if needle.is_empty() {
        return Vec::new();
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        // Compare lowercased characters one source character at a time.
        let mut k = 0;
        let mut j = i;
        while j < chars.len() && k < needle.len() {
            let lower: Vec<char> = chars[j].1.to_lowercase().collect();
            if needle.len() - k < lower.len() || needle[k..k + lower.len()] != lower[..] {
                break;
            }
            k += lower.len();
            j += 1;
        }
        if k == needle.len() {
            let end = chars.get(j).map_or(text.len(), |(b, _)| *b);
            out.push((chars[i].0, end));
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    out
}

impl LearnPane {
    /// ⌘F: opens the bar (or focuses it), seeded with a one-line selection.
    pub fn open_explainer_find(&mut self, _: &FindInExplainer, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_mut() else { return };
        let seed = state.selection.borrow().selected().map(|s| s.text).filter(|t| !t.is_empty() && !t.contains('\n'));
        if let Some(find) = &state.find {
            let input = find.input.clone();
            if let Some(seed) = seed {
                input.update(cx, |input, cx| input.set_value(seed, window, cx));
            }
            input.update(cx, |input, cx| input.focus(window, cx));
            self.refresh_explainer_find(true, cx);
            return;
        }
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder("Find on the page");
            if let Some(seed) = &seed {
                input.set_value(seed.clone(), window, cx);
            }
            input
        });
        let subscriptions = vec![cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => this.refresh_explainer_find(true, cx),
            InputEvent::PressEnter { shift, .. } => this.step_explainer_find(!*shift, window, cx),
            _ => {}
        })];
        input.update(cx, |input, cx| input.focus(window, cx));
        state.find = Some(Find { input, _subscriptions: subscriptions });
        self.refresh_explainer_find(true, cx);
    }

    /// Closes the bar, its marks gone, the page focused again.
    pub fn close_explainer_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_mut() else { return };
        if state.find.take().is_none() {
            return;
        }
        state.selection.borrow_mut().set_found(Vec::new(), None);
        state.focus.focus(window, cx);
        cx.notify();
    }

    /// The query's matches found again; `reveal` scrolls to the current one
    /// (the first at or after where it was).
    pub fn refresh_explainer_find(&mut self, reveal: bool, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_ref() else { return };
        let Some(find) = &state.find else { return };
        let query = find.input.read(cx).value().to_string();
        let mut layer = state.selection.borrow_mut();
        let was = layer.found_current().and_then(|i| layer.found().get(i).copied());
        let mut found = Vec::new();
        for (index, unit) in &layer.units {
            for (a, b) in occurrences(&unit.text, query.trim_end_matches('\n')) {
                found.push((*index, a, b));
            }
        }
        let current = match was {
            Some((u, a, _)) => found.iter().position(|(fu, fa, _)| (*fu, *fa) >= (u, a)).or((!found.is_empty()).then_some(0)),
            None => (!found.is_empty()).then_some(0),
        };
        layer.set_found(found, current);
        drop(layer);
        if reveal {
            self.reveal_explainer_match(cx);
        }
        cx.notify();
    }

    /// The next match (or the previous), scrolled into view.
    pub fn step_explainer_find(&mut self, forward: bool, _: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_ref() else { return };
        {
            let mut layer = state.selection.borrow_mut();
            let n = layer.found().len();
            if n == 0 {
                return;
            }
            let current = layer.found_current().unwrap_or(0);
            let next = if forward { (current + 1) % n } else { (current + n - 1) % n };
            let found = layer.found().to_vec();
            layer.set_found(found, Some(next));
        }
        self.reveal_explainer_match(cx);
        cx.notify();
    }

    /// Scrolls so the current match sits a third of the way down the page's
    /// view, unless it's comfortably in view already.
    fn reveal_explainer_match(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_ref() else { return };
        let layer = state.selection.borrow();
        let Some((unit, a, b)) = layer.found_current().and_then(|i| layer.found().get(i).copied()) else { return };
        let Some(rect) = layer.units.get(&unit).and_then(|u| u.rects(a, b).into_iter().next()) else { return };
        let view = state.scroll.bounds();
        let margin = px(48.);
        if rect.top() >= view.top() + margin && rect.bottom() <= view.bottom() - margin {
            return;
        }
        let offset = state.scroll.offset();
        let max = state.scroll.max_offset().y;
        let y = (offset.y - (rect.top() - (view.top() + view.size.height / 3.))).clamp(-max, px(0.));
        state.scroll.set_offset(point(offset.x, y));
        cx.notify();
    }

    /// The bar: the field, "k of n", previous, next and close.
    pub(super) fn render_explainer_find(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.explainer.as_ref()?;
        let find = state.find.as_ref()?;
        let c = *ui::colors(cx);
        let layer = state.selection.borrow();
        let n = layer.found().len();
        let empty = find.input.read(cx).value().is_empty();
        let count = match (empty, n, layer.found_current()) {
            (true, _, _) => String::new(),
            (false, 0, _) => "No matches".to_owned(),
            (false, n, Some(i)) => format!("{} of {n}", i + 1),
            (false, n, None) => format!("{n}"),
        };
        let button = |id: &'static str| ui::Button::new(id).quiet().xsmall();
        Some(
            ui::themed(
                c.floating_scope(),
                ui::floating_surface(&c)
                    .id("learn-explainer-find")
                    .occlude()
                    .absolute()
                    .top(px(8.))
                    .right(px(20.))
                    .w(px(320.))
                    .p(px(5.))
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .child(ui::TextField::new(&find.input).xsmall().leading_icon("search").flex_1().min_w_0())
                    .child(
                        div()
                            .flex_none()
                            .min_w(px(64.))
                            .px(px(4.))
                            .text_style(ui::Type::Caption)
                            .tabular_nums()
                            .text_color(c.muted_foreground)
                            .text_center()
                            .whitespace_nowrap()
                            .child(count),
                    )
                    .child(
                        button("learn-find-previous")
                            .icon("arrow-up")
                            .disabled(n == 0)
                            .tooltip_with(ui::Tip::new("Previous match").shortcut("⇧↵"))
                            .on_click(cx.listener(|this, _, window, cx| this.step_explainer_find(false, window, cx))),
                    )
                    .child(
                        button("learn-find-next")
                            .icon("arrow-down")
                            .disabled(n == 0)
                            .tooltip_with(ui::Tip::new("Next match").shortcut("↵"))
                            .on_click(cx.listener(|this, _, window, cx| this.step_explainer_find(true, window, cx))),
                    )
                    .child(
                        button("learn-find-close")
                            .icon("x")
                            .tooltip_with(ui::Tip::new("Close").shortcut("Esc"))
                            .on_click(cx.listener(|this, _, window, cx| this.close_explainer_find(window, cx))),
                    ),
            )
            .into_any_element(),
        )
    }

    /// Verification runs: the matches (unit, start, end) and the current one.
    pub fn explainer_find_for_test(&self) -> Option<(Vec<(usize, usize, usize)>, Option<usize>)> {
        let state = self.explainer.as_ref()?;
        state.find.as_ref()?;
        let layer = state.selection.borrow();
        Some((layer.found().to_vec(), layer.found_current()))
    }

    /// Verification runs: the find field's text set, as if typed.
    pub fn set_explainer_find_for_test(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.explainer.as_ref().and_then(|s| s.find.as_ref()).map(|f| f.input.clone()) else { return };
        input.update(cx, |input, cx| input.set_value(query.to_owned(), window, cx));
        self.refresh_explainer_find(true, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::occurrences;

    #[test]
    fn finds_ignoring_case() {
        assert_eq!(occurrences("Grad and grad, GRAD.", "grad"), vec![(0, 4), (9, 13), (15, 19)]);
        assert_eq!(occurrences("ə∂L/∂a", "∂l"), vec![(2, 6)]);
        assert!(occurrences("abc", "").is_empty());
        assert_eq!(occurrences("aaa", "aa"), vec![(0, 2)]);
    }
}
