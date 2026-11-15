//! The PDF reader in Vim mode (docs/keymaps.md → Readers; docs/research/keymaps.md
//! §5.9), beyond the registry's plain keys:
//!
//! - **Link hints** (`f`, zathura's and Vimium's): a label over each link
//!   annotation in view, drawn on the floating material; typing a label
//!   follows the link as a click would, ⌫ takes a letter back, any other
//!   key or Esc cancels.
//! - **Visual mode** (`v`) over the text layer: a selection from the first
//!   text in view (or the mouse's selection), moved by `h`
//!   `l` (a character), `w` `b` `e` (words), `j` `k` (a text line: a
//!   PDF.js text item), `0` `$` (the line's ends), `o` (the other end);
//!   `y` copies it, Esc or `v` leaves.
//!
//! Both take every key while they are on (`vim_mode::register`); otherwise
//! the reader's keys are the registry's, through the Vim layer.

use super::PdfPane;
use super::text::TextPos;
use crate::vim_mode::EditorKey;
use editor_core::vim::KeyCode;
use gpui_kit::*;

actions!(pdf_pane, [LinkHints, VisualMode, ToggleOutline, GoToPage]);

/// The reader's Vim state.
#[derive(Default)]
pub struct PdfVim {
    hints: Option<Hints>,
    visual: Option<Visual>,
    /// `v` waits for the text of the pages in view.
    visual_waits: bool,
}

struct Hints {
    /// Label, where the link shows (window coordinates) and the link.
    items: Vec<(String, Bounds<Pixels>, super::model::Link)>,
    typed: String,
}

#[derive(Clone, Copy, Debug)]
struct Visual {
    anchor: TextPos,
    head: TextPos,
}

/// Where a visual-mode motion goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Down,
    Up,
    WordNext,
    WordBack,
    WordEnd,
    LineStart,
    LineEnd,
}

/// The word class of a character (Vim's `iskeyword`: letters, digits, `_`).
fn class(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}

/// A motion in one page's text items (`items[i]` is item `i`'s text):
/// `(item, unit)` to where it lands, staying on the page. Offsets count
/// UTF-16 units, as the text layer's do.
pub fn motion(items: &[&str], at: (usize, u32), motion: Motion) -> (usize, u32) {
    // Every character of the page, in order: (item, its first unit, char),
    // with a blank between items (a line's end).
    let mut cells: Vec<(usize, u32, char)> = Vec::new();
    let mut index = None;
    for (item, text) in items.iter().enumerate() {
        let mut unit = 0u32;
        for c in text.chars() {
            if item == at.0 && unit <= at.1 && at.1 < unit + c.len_utf16() as u32 {
                index = Some(cells.len());
            }
            cells.push((item, unit, c));
            unit += c.len_utf16() as u32;
        }
        if index.is_none() && item == at.0 {
            index = Some(cells.len().saturating_sub(1));
        }
        cells.push((item, unit, '\n'));
    }
    let Some(mut i) = index else { return at };
    let last = cells.len().saturating_sub(1);
    let line_of = |i: usize| cells[i].0;
    let is_text = |i: usize| cells[i].2 != '\n';
    match motion {
        Motion::Right => {
            let mut next = i + 1;
            while next <= last && !is_text(next) {
                next += 1;
            }
            if next <= last {
                i = next;
            }
        }
        Motion::Left => {
            let mut back = i;
            while back > 0 {
                back -= 1;
                if is_text(back) {
                    i = back;
                    break;
                }
            }
        }
        Motion::Down | Motion::Up => {
            let line = line_of(i);
            let column = cells[i].1;
            let target = if motion == Motion::Down {
                (line + 1..items.len()).find(|&l| !items[l].is_empty())
            } else {
                (0..line).rev().find(|&l| !items[l].is_empty())
            };
            if let Some(target) = target
                && let Some(j) = cells
                    .iter()
                    .rposition(|c| c.0 == target && c.2 != '\n' && c.1 <= column)
                    .or_else(|| cells.iter().position(|c| c.0 == target && c.2 != '\n'))
            {
                i = j;
            }
        }
        Motion::LineStart => {
            if let Some(j) = cells.iter().position(|c| c.0 == line_of(i) && c.2 != '\n') {
                i = j;
            }
        }
        Motion::LineEnd => {
            if let Some(j) = cells.iter().rposition(|c| c.0 == line_of(i) && c.2 != '\n') {
                i = j;
            }
        }
        Motion::WordNext => {
            let start = class(cells[i].2);
            if start != 0 {
                while i < last && class(cells[i].2) == start {
                    i += 1;
                }
            }
            while i < last && class(cells[i].2) == 0 {
                i += 1;
            }
            if !is_text(i) {
                // The page's end: its last character.
                while i > 0 && !is_text(i) {
                    i -= 1;
                }
            }
        }
        Motion::WordEnd => {
            if i < last {
                i += 1;
            }
            while i < last && class(cells[i].2) == 0 {
                i += 1;
            }
            let run = class(cells[i].2);
            while i < last && run != 0 && class(cells[i + 1].2) == run {
                i += 1;
            }
            while i > 0 && !is_text(i) {
                i -= 1;
            }
        }
        Motion::WordBack => {
            i = i.saturating_sub(1);
            while i > 0 && class(cells[i].2) == 0 {
                i -= 1;
            }
            let run = class(cells[i].2);
            while i > 0 && run != 0 && class(cells[i - 1].2) == run {
                i -= 1;
            }
        }
    }
    (cells[i].0, cells[i].1)
}

impl PdfPane {
    /// Registers the reader with `vim_mode`'s interceptor: while hints or
    /// visual mode are on, its keys come here first.
    pub(super) fn register_vim(&self, cx: &mut Context<Self>) {
        let pane = cx.weak_entity();
        crate::vim_mode::register(&self.focus_handle, move |keystroke, window, cx| {
            pane.update(cx, |pane, cx| pane.vim_key(keystroke, window, cx)).unwrap_or(EditorKey::Off)
        });
    }

    /// Whether visual mode is on (the pane header's badge).
    pub fn in_visual(&self) -> bool {
        self.vim.visual.is_some()
    }

    /// The hints' labels, for verification runs.
    pub fn hints_for_test(&self) -> Option<Vec<String>> {
        self.vim.hints.as_ref().map(|h| h.items.iter().map(|i| i.0.clone()).collect())
    }

    fn vim_key(&mut self, keystroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> EditorKey {
        if keystroke.modifiers.platform {
            return EditorKey::Off;
        }
        if self.vim.hints.is_some() {
            self.hint_key(keystroke, cx);
            return EditorKey::Taken;
        }
        if self.vim.visual.is_some() {
            return self.visual_key(keystroke, window, cx);
        }
        EditorKey::Off
    }

    // ---- hints ----

    /// `f`: hints over the links in view.
    fn start_hints(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
        let view = Bounds::new(self.origin, size(px(self.viewport.0 as f32), px(self.viewport.1 as f32)));
        let mut found = Vec::new();
        for page in super::layout::visible(&self.layout, self.viewport_rect()) {
            let Some(links) = self.links.get(&page.index).cloned() else { continue };
            for link in links.iter() {
                if link.url.is_none() && link.dest.is_none() && link.action.is_none() {
                    continue;
                }
                let Some(bounds) = self.area_rect(page.index, link.rect) else { continue };
                if bounds.intersects(&view) {
                    found.push((bounds, link.clone()));
                }
            }
        }
        found.sort_by(|a, b| {
            f32::from(a.0.origin.y).total_cmp(&f32::from(b.0.origin.y)).then(f32::from(a.0.origin.x).total_cmp(&f32::from(b.0.origin.x)))
        });
        if found.is_empty() {
            self.show_feedback("No links on the pages in view", cx);
            return;
        }
        let labels = crate::hints::hint_labels(found.len());
        log::info!("pdf vim: {} hints", found.len());
        self.vim.hints = Some(Hints {
            items: labels.into_iter().zip(found).map(|(label, (bounds, link))| (label, bounds, link)).collect(),
            typed: String::new(),
        });
        cx.notify();
    }

    fn hint_key(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) {
        let Some(hints) = self.vim.hints.as_mut() else { return };
        let key = crate::vim_mode::key_of(keystroke);
        match key.as_ref().map(|k| (k.code, k.ctrl || k.cmd || k.alt)) {
            Some((KeyCode::Backspace, false)) => {
                hints.typed.pop();
            }
            Some((KeyCode::Char(c), false)) if c.is_ascii_alphabetic() => {
                hints.typed.push(c.to_ascii_lowercase());
                let matching: Vec<usize> =
                    hints.items.iter().enumerate().filter(|(_, h)| h.0.starts_with(&hints.typed)).map(|(i, _)| i).collect();
                match matching.as_slice() {
                    [] => self.vim.hints = None,
                    [i] if hints.items[*i].0 == hints.typed => {
                        let link = hints.items[*i].2.clone();
                        self.vim.hints = None;
                        log::info!("pdf vim: follow {:?} {:?}", link.url, link.dest.as_ref().map(|d| d.page));
                        self.follow(&link, cx);
                    }
                    _ => {}
                }
            }
            _ => self.vim.hints = None,
        }
        cx.notify();
    }

    // ---- visual mode ----

    /// `v`: visual mode from the mouse's selection, else from the first
    /// text on the first page in view.
    fn start_visual(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
        if !self.begin_visual(cx) {
            // The text in view isn't read yet: it is asked for, and visual
            // mode begins when it comes.
            let pages: Vec<usize> = super::layout::visible(&self.layout, self.viewport_rect()).iter().map(|p| p.index).collect();
            log::info!("pdf vim: visual waits for the text of pages {pages:?}");
            for page in pages {
                self.request(super::Request::Text(page), super::model::priority::VISIBLE);
            }
            self.vim.visual_waits = true;
        }
    }

    /// The text of a page came: a waiting `v` begins.
    pub(super) fn vim_text_arrived(&mut self, cx: &mut Context<Self>) {
        if self.vim.visual_waits && self.begin_visual(cx) {
            self.vim.visual_waits = false;
        }
    }

    fn begin_visual(&mut self, cx: &mut Context<Self>) -> bool {
        let visual = match self.ordered() {
            Some((start, end)) => Some(Visual { anchor: start, head: TextPos { offset: end.offset.saturating_sub(1), ..end } }),
            // The first text on the first page in view.
            None => super::layout::visible(&self.layout, self.viewport_rect()).iter().find_map(|page| {
                let item = self.texts.get(&page.index)?.items.iter().position(|i| i.units > 0)?;
                let at = TextPos { page: page.index, item, offset: 0 };
                Some(Visual { anchor: at, head: at })
            }),
        };
        let Some(visual) = visual else { return false };
        log::info!("pdf vim: visual from {:?}", visual.head);
        self.vim.visual = Some(visual);
        self.show_visual(cx);
        cx.emit(super::PdfPaneEvent::VimMode);
        true
    }

    fn leave_visual(&mut self, cx: &mut Context<Self>) {
        if self.vim.visual.take().is_some() {
            self.set_selection(None, cx);
            cx.emit(super::PdfPaneEvent::VimMode);
        }
    }

    /// The selection follows visual mode's two ends, the head's character
    /// included.
    fn show_visual(&mut self, cx: &mut Context<Self>) {
        let Some(Visual { anchor, head }) = self.vim.visual else { return };
        let (start, end) = if anchor <= head { (anchor, head) } else { (head, anchor) };
        let units = self.texts.get(&end.page).and_then(|t| t.items.get(end.item)).map_or(end.offset + 1, |i| i.units);
        self.set_selection(Some((start, TextPos { offset: (end.offset + 1).min(units), ..end })), cx);
    }

    fn visual_key(&mut self, keystroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> EditorKey {
        let Some(key) = crate::vim_mode::key_of(keystroke) else { return EditorKey::Taken };
        let Some(mut visual) = self.vim.visual else { return EditorKey::Off };
        if key.ctrl || key.alt {
            // ⌃D ⌃U, ⌃W and ⌃hjkl stay the reader's and the layer's.
            return EditorKey::Off;
        }
        let step = match key.code {
            KeyCode::Escape | KeyCode::Char('v') => {
                self.leave_visual(cx);
                return EditorKey::Taken;
            }
            KeyCode::Char('y') => {
                let text = self.selected_text();
                if !text.is_empty() {
                    super::copy_text(text, cx);
                    crate::vim_layer::say("Copied", window, cx);
                }
                self.leave_visual(cx);
                return EditorKey::Taken;
            }
            KeyCode::Char('o') => {
                std::mem::swap(&mut visual.anchor, &mut visual.head);
                None
            }
            KeyCode::Char('h') | KeyCode::Left => Some(Motion::Left),
            KeyCode::Char('l') | KeyCode::Right => Some(Motion::Right),
            KeyCode::Char('j') | KeyCode::Down => Some(Motion::Down),
            KeyCode::Char('k') | KeyCode::Up => Some(Motion::Up),
            KeyCode::Char('w' | 'W') => Some(Motion::WordNext),
            KeyCode::Char('b' | 'B') => Some(Motion::WordBack),
            KeyCode::Char('e' | 'E') => Some(Motion::WordEnd),
            KeyCode::Char('0' | '^') | KeyCode::Home => Some(Motion::LineStart),
            KeyCode::Char('$') | KeyCode::End => Some(Motion::LineEnd),
            // The leader, `:` and the rest: the layer's, as in normal mode.
            KeyCode::Char(' ' | '\\' | ':') => return EditorKey::Off,
            _ => return EditorKey::Taken,
        };
        if let Some(step) = step {
            let page = visual.head.page;
            let Some(text) = self.texts.get(&page).cloned() else { return EditorKey::Taken };
            let items: Vec<&str> = text.items.iter().map(|i| i.text.as_str()).collect();
            let (mut item, mut offset) = motion(&items, (visual.head.item, visual.head.offset), step);
            let mut next_page = page;
            // Past the page's first or last line: the next page's text.
            if (item, offset) == (visual.head.item, visual.head.offset)
                && matches!(step, Motion::Down | Motion::Right | Motion::WordNext | Motion::Up | Motion::Left | Motion::WordBack)
            {
                let forward = matches!(step, Motion::Down | Motion::Right | Motion::WordNext);
                let other = if forward { page + 1 } else { page.wrapping_sub(1) };
                if let Some(other_text) = self.texts.get(&other).filter(|t| !t.items.is_empty()) {
                    next_page = other;
                    item = if forward {
                        other_text.items.iter().position(|i| i.units > 0).unwrap_or(0)
                    } else {
                        other_text.items.iter().rposition(|i| i.units > 0).unwrap_or(0)
                    };
                    offset = 0;
                }
            }
            visual.head = TextPos { page: next_page, item, offset };
        }
        self.vim.visual = Some(visual);
        self.show_visual(cx);
        EditorKey::Taken
    }

    // ---- drawing ----

    /// The hints, over the reading area, on the floating material.
    pub(super) fn render_vim(&self, cx: &App) -> Option<AnyElement> {
        let hints = self.vim.hints.as_ref()?;
        let c = ::ui::colors(cx);
        let typed = hints.typed.len();
        let labels = hints.items.iter().filter(|h| h.0.starts_with(&hints.typed)).map(|(label, bounds, _)| {
            let tag = ::ui::floating_surface(c)
                .rounded(px(4.))
                .px(px(4.))
                .py(px(1.))
                .font_family(::ui::MONO)
                .text_size(px(11.))
                .line_height(px(14.))
                .flex()
                .child(div().text_color(c.muted_foreground).child(label[..typed].to_uppercase()))
                .child(div().text_color(c.foreground).font_weight(FontWeight::SEMIBOLD).child(label[typed..].to_uppercase()));
            div().absolute().left(bounds.origin.x - self.origin.x).top(bounds.origin.y - self.origin.y).child(::ui::floating(tag, px(4.)))
        });
        Some(div().absolute().top_0().left_0().size_full().overflow_hidden().children(labels).into_any_element())
    }

    /// The actions above.
    pub(super) fn vim_listeners<E: InteractiveElement>(&self, root: E, cx: &mut Context<Self>) -> E {
        root.on_action(cx.listener(|this, _: &LinkHints, window, cx| this.start_hints(window, cx)))
            .on_action(cx.listener(|this, _: &VisualMode, window, cx| this.start_visual(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleOutline, _, cx| {
                let shown = this.prefs.sidebar && this.prefs.sidebar_mode == super::SidebarMode::Outline;
                if !shown {
                    this.set_sidebar_mode(super::SidebarMode::Outline, cx);
                }
                this.toggle_sidebar(!shown, cx);
            }))
            .on_action(cx.listener(|this, _: &GoToPage, window, cx| this.open_page_entry(window, cx)))
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would replace the standard one.
    use super::{Motion, motion};

    #[test]
    fn visual_motions_move_through_the_text_items() {
        let items = ["The quick fox", "", "jumps over"];
        assert_eq!(motion(&items, (0, 0), Motion::Right), (0, 1));
        assert_eq!(motion(&items, (0, 12), Motion::Right), (2, 0));
        assert_eq!(motion(&items, (2, 0), Motion::Left), (0, 12));
        assert_eq!(motion(&items, (0, 0), Motion::WordNext), (0, 4));
        assert_eq!(motion(&items, (0, 10), Motion::WordNext), (2, 0));
        assert_eq!(motion(&items, (0, 0), Motion::WordEnd), (0, 2));
        assert_eq!(motion(&items, (2, 6), Motion::WordBack), (2, 0));
        assert_eq!(motion(&items, (2, 0), Motion::WordBack), (0, 10));
        // Lines skip the empty item and keep the column where they can.
        assert_eq!(motion(&items, (0, 5), Motion::Down), (2, 5));
        assert_eq!(motion(&items, (0, 12), Motion::Down), (2, 9));
        assert_eq!(motion(&items, (2, 3), Motion::Up), (0, 3));
        assert_eq!(motion(&items, (2, 3), Motion::Down), (2, 3));
        assert_eq!(motion(&items, (0, 5), Motion::LineEnd), (0, 12));
        assert_eq!(motion(&items, (0, 5), Motion::LineStart), (0, 0));
    }
}
