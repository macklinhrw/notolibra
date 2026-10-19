//! The Outline pane (`src/workspace/OutlinePane.tsx`, `OutlineDepth.tsx`,
//! `.outline-*` in `panes.css`): the headings of the note view focused last
//! (any view of any note, Write, Read or source), from its editor's syntax
//! tree, so unsaved edits show at once.
//!
//! - **Current section:** the heading at or above the editor's position
//!   64 px below its top (`outlinePosition`), on a subtle surface with the
//!   accent's semibold text; when folding or the depth bar hides it, its
//!   nearest visible ancestor (0.2.24). It scrolls into view when it changes.
//! - **Folding and depth:** chevrons fold a heading's children (`collapsed`,
//!   keyed by path and heading id, at most 1,000); the depth bar's seven
//!   dots expand to a level (`level`), with `H2: 4`-style tips; folding by
//!   hand resets the depth. Search (`query`) keeps ancestors and expands
//!   everything; it clears when another note becomes the source.
//! - **Navigation:** a click scrolls the heading to the top without moving
//!   focus; ↑↓ Home End move between rows, → expands or enters, ← folds or
//!   leaves, Enter jumps and focuses the editor, Space jumps keeping focus,
//!   `/` searches.
//!
//! The view hears from the editor only through an observer that recomputes
//! the outline when the text's version changes and the section when the
//! position changes, and redraws only when either changed. Rows are a
//! virtualized list.

use super::field::{Field, FieldKey};
use super::{Pal, ToolEvent, UI_FONT, patch};
use crate::editor::{NoteEditor, ViewMode};
use crate::icons;
use crate::note_pane::NotePane;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use note_model::outline::{Outline, label_text, note_outline, outline_of};
use serde_json::Value;
use std::collections::HashSet;

actions!(outline, [OutlineUp, OutlineDown, OutlineHome, OutlineEnd, OutlineLeft, OutlineRight, OutlineEnter, OutlineSpace, OutlineSearch]);

const CONTEXT: &str = "OutlineTree";

pub fn init(cx: &mut App) {
    let c = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("up", OutlineUp, c),
        KeyBinding::new("down", OutlineDown, c),
        KeyBinding::new("home", OutlineHome, c),
        KeyBinding::new("end", OutlineEnd, c),
        KeyBinding::new("left", OutlineLeft, c),
        KeyBinding::new("right", OutlineRight, c),
        KeyBinding::new("enter", OutlineEnter, c),
        KeyBinding::new("space", OutlineSpace, c),
        KeyBinding::new("/", OutlineSearch, c),
    ]);
}

/// The note view the outline follows.
struct Source {
    pane: String,
    path: String,
    editor: Entity<NoteEditor>,
    version: u64,
    mode: ViewMode,
    _observer: Subscription,
}

pub struct OutlinePane {
    source: Option<Source>,
    outline: Outline,
    /// The editor position the current section is read at.
    position: usize,
    query: String,
    level: u8,
    collapsed: Vec<String>,
    field: Entity<Field>,
    /// Rows shown: (heading index, depth).
    rows: Vec<(usize, usize)>,
    list: ListState,
    focused_row: Option<usize>,
    keyboard: bool,
    hovered: Option<usize>,
    depth_hover: Option<u8>,
    depth_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    dragging_depth: bool,
    last_current: Option<usize>,
    /// The search was cleared without a window; the field follows at the
    /// next render.
    clear_field: bool,
    tree_focused: bool,
    reread_task: Option<Task<()>>,
    pub focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl OutlinePane {
    pub fn new(state: &serde_json::Map<String, Value>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = state.get("query").and_then(Value::as_str).unwrap_or("").to_owned();
        let level = state.get("level").and_then(Value::as_f64).map_or(0, |l| l.clamp(0., 6.) as u8);
        let collapsed = state.get("collapsed").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default();
        let weak = cx.entity().downgrade();
        let field = cx.new(|cx| {
            let changed = weak.clone();
            let mut field = Field::new("Search headings…", &query, 12., window, cx, move |text, _, cx| {
                let _ = changed.update(cx, |this, cx| this.set_query(text, cx));
            });
            let keys = weak.clone();
            field.on_key(move |key, window, cx| keys.update(cx, |this, cx| this.field_key(key, window, cx)).unwrap_or(false));
            field
        });
        let subscriptions = vec![cx.observe_global::<crate::appearance::Appearance>(|this: &mut Self, cx| {
            this.refresh_rows(cx);
        })];
        OutlinePane {
            source: None,
            outline: Outline::default(),
            position: 0,
            query,
            level,
            collapsed,
            field,
            rows: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, px(200.)),
            focused_row: None,
            keyboard: false,
            hovered: None,
            depth_hover: None,
            depth_bounds: Default::default(),
            dragging_depth: false,
            last_current: None,
            clear_field: false,
            tree_focused: false,
            reread_task: None,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// Follows a note view (`noteViews.source`): `None` when there is none.
    pub fn set_source(&mut self, source: Option<(String, Entity<NotePane>)>, cx: &mut Context<Self>) {
        let Some((pane, note)) = source else {
            if self.source.take().is_some() {
                self.outline = Outline::default();
                self.refresh_rows(cx);
            }
            return;
        };
        let path = note.read(cx).open_path().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        let editor = note.read(cx).editor();
        if let Some(current) = &self.source
            && current.pane == pane
            && current.editor == editor
            && current.path == path
        {
            return;
        }
        let path_changed = self.source.as_ref().is_none_or(|s| s.path != path);
        let observer = cx.observe(&editor, |this: &mut Self, editor, cx| this.editor_changed(&editor, cx));
        self.source = Some(Source { pane, path, editor: editor.clone(), version: u64::MAX, mode: ViewMode::Live, _observer: observer });
        if path_changed && !self.query.is_empty() {
            self.query.clear();
            cx.emit(ToolEvent::State(patch("query", Value::String(String::new()))));
            self.clear_field = true;
        }
        self.editor_changed(&editor, cx);
    }

    /// The editor notified. A new position may move the current section
    /// (checked at once, cheaply); a new version re-reads the outline 80 ms
    /// after typing pauses, off the keystroke's frame, as Electron's worker
    /// analysis arrives after it. Rows are rebuilt only when the headings
    /// changed; otherwise only the highlight may move.
    fn editor_changed(&mut self, editor: &Entity<NoteEditor>, cx: &mut Context<Self>) {
        let Some(source) = self.source.as_mut() else { return };
        let (version, mode, position) = {
            let editor = editor.read(cx);
            (editor.version(), editor.mode(), editor.top_position() as usize)
        };
        if version != source.version || mode != source.mode {
            let first = source.version == u64::MAX || mode != source.mode;
            source.version = version;
            source.mode = mode;
            if first {
                self.reread(cx);
            } else if self.reread_task.is_none() {
                self.reread_task = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(80)).await;
                    let _ = this.update(cx, |this, cx| {
                        this.reread_task = None;
                        this.reread(cx);
                    });
                }));
            }
        }
        if position != self.position {
            let before = self.current();
            self.position = position;
            if self.current() != before {
                self.current_moved(cx);
            }
        }
    }

    /// Reads the source editor's headings again.
    fn reread(&mut self, cx: &mut Context<Self>) {
        let Some(source) = &self.source else { return };
        let outline = {
            let editor = source.editor.read(cx);
            // Markdown source shows the whole file, header included.
            if editor.mode() == ViewMode::Source { note_outline(editor.text()) } else { outline_of(editor.text(), editor.tree(), 0) }
        };
        let same_shape = outline.headings.len() == self.outline.headings.len()
            && outline.headings.iter().zip(&self.outline.headings).all(|(a, b)| a.id == b.id && a.title == b.title && a.level == b.level && a.parent == b.parent);
        let before = self.current();
        self.outline = outline;
        if !same_shape {
            self.refresh_rows(cx);
        } else if self.current() != before {
            self.current_moved(cx);
        }
    }

    /// The highlight moved: redraw, and keep it in view.
    fn current_moved(&mut self, cx: &mut Context<Self>) {
        let current = self.current();
        if current != self.last_current {
            self.last_current = current;
            if self.query.is_empty()
                && let Some(row) = current.and_then(|c| self.rows.iter().position(|(i, _)| *i == c))
            {
                self.list.scroll_to_reveal_item(row);
            }
        }
        cx.notify();
    }

    fn key(&self, index: usize) -> String {
        format!("{}:{}", self.source.as_ref().map_or("", |s| s.path.as_str()), self.outline.headings[index].id)
    }

    fn expanded(&self, index: usize) -> bool {
        !self.query.is_empty() || (!self.collapsed.contains(&self.key(index)) && (self.level == 0 || self.outline.headings[index].level < self.level))
    }

    fn refresh_rows(&mut self, cx: &mut Context<Self>) {
        let filter = self.outline.matching(&self.query);
        let collapsed: HashSet<String> = self.collapsed.iter().cloned().collect();
        let path = self.source.as_ref().map_or(String::new(), |s| s.path.clone());
        let (query, level) = (self.query.clone(), self.level);
        let outline = &self.outline;
        let rows = outline.visible(filter.as_ref(), |i| {
            !query.is_empty() || (!collapsed.contains(&format!("{path}:{}", outline.headings[i].id)) && (level == 0 || outline.headings[i].level < level))
        });
        let old = self.list.item_count();
        self.rows = rows;
        self.list.splice(0..old, self.rows.len());
        let current = self.current();
        if current != self.last_current {
            self.last_current = current;
            if self.query.is_empty()
                && let Some(row) = current.and_then(|c| self.rows.iter().position(|(i, _)| *i == c))
            {
                self.list.scroll_to_reveal_item(row);
            }
        }
        cx.notify();
    }

    /// The highlighted heading.
    fn current(&self) -> Option<usize> {
        let visible: HashSet<usize> = self.rows.iter().map(|(i, _)| *i).collect();
        self.outline.highlighted(self.outline.section(self.position), &visible)
    }

    fn set_query(&mut self, text: String, cx: &mut Context<Self>) {
        if text == self.query {
            return;
        }
        self.query = text;
        cx.emit(ToolEvent::State(patch("query", Value::String(self.query.clone()))));
        self.refresh_rows(cx);
    }

    fn set_level(&mut self, level: u8, cx: &mut Context<Self>) {
        if level == self.level && self.collapsed.is_empty() {
            return;
        }
        self.level = level;
        self.collapsed.clear();
        let mut state = patch("level", Value::from(level));
        state.insert("collapsed".into(), Value::Array(Vec::new()));
        cx.emit(ToolEvent::State(state));
        self.refresh_rows(cx);
    }

    /// Folds or unfolds a heading; the depth goes back to all levels.
    fn toggle(&mut self, index: usize, cx: &mut Context<Self>) {
        let key = self.key(index);
        if self.expanded(index) {
            self.collapsed.retain(|k| *k != key);
            self.collapsed.push(key);
        } else {
            self.collapsed.retain(|k| *k != key);
        }
        if self.collapsed.len() > 1000 {
            let excess = self.collapsed.len() - 1000;
            self.collapsed.drain(..excess);
        }
        self.level = 0;
        let mut state = patch("collapsed", Value::Array(self.collapsed.iter().cloned().map(Value::String).collect()));
        state.insert("level".into(), Value::from(0));
        cx.emit(ToolEvent::State(state));
        self.refresh_rows(cx);
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.query.clear();
        self.level = 0;
        self.collapsed.clear();
        self.field.update(cx, |field, cx| field.set_text("", window, cx));
        let mut state = patch("query", Value::String(String::new()));
        state.insert("level".into(), Value::from(0));
        state.insert("collapsed".into(), Value::Array(Vec::new()));
        cx.emit(ToolEvent::State(state));
        self.refresh_rows(cx);
    }

    fn jump(&mut self, index: usize, focus: bool, cx: &mut Context<Self>) {
        if let Some(source) = &self.source {
            cx.emit(ToolEvent::Jump { pane: source.pane.clone(), position: self.outline.headings[index].from, focus });
        }
    }

    pub fn focus_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focused_row.is_none() {
            self.focused_row = self.current().or_else(|| self.rows.first().map(|(i, _)| *i));
        }
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn field_key(&mut self, key: FieldKey, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match key {
            FieldKey::Escape => {
                self.field.update(cx, |field, cx| field.set_text("", window, cx));
                self.set_query(String::new(), cx);
                true
            }
            FieldKey::Down | FieldKey::Enter { .. } => {
                self.focused_row = self.rows.first().map(|(i, _)| *i);
                self.keyboard = true;
                window.focus(&self.focus_handle, cx);
                cx.notify();
                true
            }
            _ => false,
        }
    }

    fn move_focus(&mut self, to: impl FnOnce(&Self, Option<usize>) -> Option<usize>, cx: &mut Context<Self>) {
        let at = self.focused_row.and_then(|f| self.rows.iter().position(|(i, _)| *i == f));
        if let Some(row) = to(self, at) {
            self.focused_row = Some(self.rows[row].0);
            self.keyboard = true;
            self.list.scroll_to_reveal_item(row);
            cx.notify();
        }
    }

    pub fn rows_for_test(&self) -> Vec<(String, usize, bool)> {
        let current = self.current();
        self.rows.iter().map(|&(i, depth)| (self.outline.headings[i].title.clone(), depth, Some(i) == current)).collect()
    }

    pub fn heading_from_for_test(&self, title: &str) -> Option<usize> {
        self.outline.headings.iter().find(|h| h.title == title).map(|h| h.from)
    }

    pub fn toggle_for_test(&mut self, title: &str, cx: &mut Context<Self>) -> bool {
        let Some(index) = self.outline.headings.iter().position(|h| h.title == title) else { return false };
        self.toggle(index, cx);
        true
    }

    pub fn set_level_for_test(&mut self, level: u8, cx: &mut Context<Self>) {
        self.set_level(level, cx);
    }

    pub fn search_for_test(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| field.set_text(text, window, cx));
        self.set_query(text.to_owned(), cx);
    }

    pub fn row_bounds_for_test(&self, title: &str) -> Option<Bounds<Pixels>> {
        let index = self.outline.headings.iter().position(|h| h.title == title)?;
        let row = self.rows.iter().position(|(i, _)| *i == index)?;
        self.list.bounds_for_item(row)
    }

    pub fn level_for_test(&self) -> u8 {
        self.level
    }

    pub fn position_for_test(&self) -> usize {
        self.position
    }

    pub fn depth_bounds_for_test(&self) -> Bounds<Pixels> {
        self.depth_bounds.get()
    }
}

/// Inline formatting of a heading label (`HeadingLabel`: emphasis, strong,
/// strikethrough and code; links as their text): the text and its runs.
fn label_runs(title: &str, font: &Font, mono: &SharedString, color: Hsla, code_bg: Hsla) -> (SharedString, Vec<TextRun>) {
    use markdown::NodeKind as K;
    let source = label_text(title);
    let tree = markdown::parse(&source);
    // Per byte: dropped (a mark or a link's destination), or its styles.
    let mut drop = vec![false; source.len()];
    let mut bold = vec![false; source.len()];
    let mut italic = vec![false; source.len()];
    let mut strike = vec![false; source.len()];
    let mut code = vec![false; source.len()];
    for node in tree.raw() {
        let range = node.from as usize..(node.to as usize).min(source.len());
        let mark = |v: &mut Vec<bool>| v[range.clone()].iter_mut().for_each(|b| *b = true);
        match node.kind {
            K::EmphasisMark | K::CodeMark | K::StrikethroughMark | K::LinkMark | K::URL | K::LinkTitle => mark(&mut drop),
            K::StrongEmphasis => mark(&mut bold),
            K::Emphasis => mark(&mut italic),
            K::Strikethrough => mark(&mut strike),
            K::InlineCode => mark(&mut code),
            K::Escape => {
                if let Some(first) = drop.get_mut(range.start) {
                    *first = true;
                }
            }
            _ => {}
        }
    }
    let mut text = String::new();
    let mut runs: Vec<TextRun> = Vec::new();
    for (at, c) in source.char_indices() {
        if drop[at] {
            continue;
        }
        let run_font = Font {
            weight: if bold[at] { FontWeight::BOLD } else { font.weight },
            style: if italic[at] { FontStyle::Italic } else { FontStyle::Normal },
            family: if code[at] { mono.clone() } else { font.family.clone() },
            ..font.clone()
        };
        let background = code[at].then_some(code_bg);
        let strikethrough = strike[at].then_some(StrikethroughStyle { thickness: px(1.), color: Some(color) });
        let len = c.len_utf8();
        text.push(c);
        match runs.last_mut() {
            Some(last) if last.font == run_font && last.background_color == background && last.strikethrough == strikethrough => last.len += len,
            _ => runs.push(TextRun { len, font: run_font, color, background_color: background, underline: None, strikethrough }),
        }
    }
    if text.is_empty() {
        text = source.clone();
        runs = vec![TextRun { len: text.len(), font: font.clone(), color, background_color: None, underline: None, strikethrough: None }];
    }
    (text.into(), runs)
}

/// The depth bar's tip: `H2: 4` or `All levels`.
fn depth_label(level: u8, counts: &[usize; 7]) -> String {
    if level == 0 { "All levels".into() } else { format!("H{level}: {}", counts[level as usize]) }
}

impl OutlinePane {
    fn render_row(&self, row: usize, pal: &Pal, cx: &mut Context<Self>) -> AnyElement {
        let Some(&(index, depth)) = self.rows.get(row) else { return div().into_any_element() };
        let heading = &self.outline.headings[index];
        let filter = self.outline.matching(&self.query);
        let has_children = self.outline.has_children(index, filter.as_ref());
        let open = self.expanded(index);
        let current = self.current() == Some(index);
        let hovered = self.hovered == Some(index);
        let focused = self.keyboard && self.focused_row == Some(index) && self.tree_focused;
        let text_color = if hovered { pal.tool_hover_text } else if current { pal.tool_active_text } else { pal.text };
        let font = Font { family: UI_FONT.into(), weight: if current { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }, ..gpui_kit::font(UI_FONT) };
        let mono = crate::editor::theme::mono_family(cx);
        let (text, runs) = label_runs(&heading.title, &font, &mono, text_color, pal.quiet_hover);
        // `.outline-children`: 8 px margin, a 1 px border, 7 px padding.
        let guides = (0..depth).map(|level| div().absolute().top_0().bottom_0().left(px(10. + 16. * level as f32 + 8.)).w(px(1.)).bg(pal.border));
        let background = if hovered { Some(pal.tool_hover) } else if current { Some(pal.tool_active) } else { None };
        let chevron = has_children.then(|| icons::icon(if open { "chevron-down" } else { "chevron-right" }, 13., if hovered { pal.tool_hover_text } else { pal.muted }));
        div()
            .relative()
            .w_full()
            .px(px(10.))
            .children(guides)
            .child(
                div()
                    .id(("outline-row", index))
                    .relative()
                    .ml(px(16. * depth as f32))
                    .min_h(px(24.))
                    .flex()
                    .items_start()
                    .rounded(px(4.))
                    .when_some(background, |d, bg| d.bg(bg))
                    .text_color(text_color)
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        let next = if *hovered { Some(index) } else if this.hovered == Some(index) { None } else { this.hovered };
                        if next != this.hovered {
                            this.hovered = next;
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .id(("outline-chevron", index))
                            .flex_none()
                            .w(px(16.))
                            .h(px(24.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .children(chevron)
                            .when(has_children, |d| {
                                d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.toggle(index, cx);
                                }))
                            }),
                    )
                    .child(
                        div()
                            .id(("outline-label", index))
                            .flex_1()
                            .min_w_0()
                            .px(px(3.))
                            .py(px(2.))
                            .cursor_pointer()
                            .child(StyledText::new(text).with_runs(runs))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.focused_row = Some(index);
                                this.keyboard = false;
                                window.focus(&this.focus_handle, cx);
                                this.jump(index, false, cx);
                                cx.notify();
                            })),
                    )
                    .when(focused, |d| d.child(div().absolute().inset_0().border_1().border_color(pal.accent).rounded(px(4.)))),
            )
            .into_any_element()
    }

    fn render_depth(&self, pal: &Pal, cx: &mut Context<Self>) -> Stateful<Div> {
        let counts = self.outline.level_counts();
        let shown = self.depth_hover.unwrap_or(self.level);
        let bounds = self.depth_bounds.clone();
        let value = self.level as f32 / 6.;
        let dots = (0..7u8).map(|level| {
            let filled = level <= self.level;
            div()
                .absolute()
                .top(px(-1.5))
                .left(relative(level as f32 / 6.))
                .ml(px(-3.))
                .size(px(6.))
                .rounded_full()
                .border_2()
                .border_color(if filled { pal.accent } else { pal.control_border })
                .bg(pal.sidebar)
        });
        let tip_visible = self.depth_hover.is_some() || self.dragging_depth;
        let tip = tip_visible.then(|| {
            let at = shown as f32 / 6.;
            let shift = if shown == 0 { 0. } else if shown == 6 { -1. } else { -0.5 };
            div()
                .absolute()
                .bottom(px(9.))
                .left(relative(at))
                .child(
                    div()
                        .relative()
                        .left(relative(shift))
                        .px(px(7.))
                        .py(px(3.))
                        .rounded(px(4.))
                        .bg(pal.pane)
                        .border_1()
                        .border_color(pal.control_border)
                        .text_size(px(11.))
                        .text_color(pal.text)
                        .whitespace_nowrap()
                        .child(depth_label(shown, &counts)),
                )
        });
        let level_at = move |x: Pixels, bounds: Bounds<Pixels>| -> u8 {
            let width = f32::from(bounds.size.width) - 8.;
            ((f32::from(x - bounds.left()) - 4.) / width.max(1.) * 6.).round().clamp(0., 6.) as u8
        };
        div()
            .id("outline-depth")
            .relative()
            .flex_none()
            .h(px(22.))
            .mx(px(12.))
            .mb(px(4.))
            .cursor_pointer()
            .child(canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().size_full())
            .child(
                div()
                    .absolute()
                    .top(px(10.))
                    .left(px(4.))
                    .right(px(4.))
                    .h(px(3.))
                    .rounded(px(2.))
                    .bg(pal.control_border)
                    .child(div().h_full().w(relative(value)).rounded(px(2.)).bg(pal.accent))
                    .children(dots)
                    // The range's thumb (`::-webkit-slider-thumb`: 8 px, `--text`).
                    .child(div().absolute().top(px(-2.5)).left(relative(value)).ml(px(-4.)).size(px(8.)).rounded_full().bg(pal.text))
                    .children(tip),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                let bounds = this.depth_bounds.get();
                let level = level_at(event.position.x, bounds);
                if this.dragging_depth && event.pressed_button == Some(MouseButton::Left) {
                    this.set_level(level, cx);
                }
                if bounds.contains(&event.position) {
                    if this.depth_hover != Some(level) {
                        this.depth_hover = Some(level);
                        cx.notify();
                    }
                } else if this.depth_hover.take().is_some() {
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !hovered && this.depth_hover.take().is_some() {
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                this.dragging_depth = true;
                let level = level_at(event.position.x, this.depth_bounds.get());
                this.set_level(level, cx);
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.dragging_depth = false;
                cx.notify();
            }))
    }
}

impl Render for OutlinePane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = Pal::new(cx);
        if std::mem::take(&mut self.clear_field) {
            self.field.update(cx, |field, cx| field.set_text("", window, cx));
        }
        let focused_field = self.field.read(cx).is_focused(window, cx);
        self.tree_focused = self.focus_handle.is_focused(window);
        self.field.update(cx, |field, _| field.set_color(pal.text));
        let clear = (!self.query.is_empty()).then(|| {
            div().id("outline-clear").flex().cursor_pointer().child(icons::icon("x", 13., pal.muted)).on_click(cx.listener(|this, _, window, cx| {
                this.field.update(cx, |field, cx| field.set_text("", window, cx));
                this.set_query(String::new(), cx);
                super::field::focus(&this.field, window, cx);
            }))
        });
        let toolbar = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .pt(px(10.))
            .px(px(8.))
            .pb(px(3.))
            .child(icons::button("outline-bottom", "arrow-down-to-line", icons::DEFAULT, 28., pal.muted).w(px(26.)).tooltip("Scroll outline to bottom").on_click(cx.listener(|this, _, _, cx| {
                this.list.scroll_to_end();
                cx.notify();
            })))
            .child(icons::button("outline-reset", "rotate-ccw", icons::DEFAULT, 28., pal.muted).w(px(26.)).tooltip("Reset search and expand headings").on_click(cx.listener(|this, _, window, cx| this.reset(window, cx))))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .bg(pal.window)
                    .rounded(px(4.))
                    .px(px(6.))
                    .child(icons::icon("search", 13., pal.muted))
                    .child(div().flex_1().min_w_0().py(px(5.)).child(self.field.clone()))
                    .children(clear)
                    .when(focused_field, |d| d.child(div().absolute().inset_0().border_1().border_color(pal.accent).rounded(px(4.)))),
            );
        let empty = |icon: bool, title: &'static str, detail: Option<&'static str>| {
            div()
                .px(px(18.))
                .py(px(32.))
                .flex()
                .flex_col()
                .items_center()
                .text_size(px(13.))
                .text_color(pal.muted)
                .when(icon, |d| d.child(icons::icon("list-tree", 23., pal.muted)))
                .child(div().my(px(10.)).child(title))
                .children(detail.map(|d| div().line_height(relative(1.6)).text_size(px(11.)).child(d)))
        };
        let body: AnyElement = if self.source.is_none() {
            empty(true, "Open a note to see its outline.", None).into_any_element()
        } else if self.outline.is_empty() {
            empty(true, "No headings in this note.", Some("Add a heading with # to build an outline.")).into_any_element()
        } else if self.rows.is_empty() {
            empty(false, "No matching headings.", None)
                .child(
                    div()
                        .id("outline-clear-search")
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(6.))
                        .text_color(pal.text)
                        .cursor_pointer()
                        .hover(|s| s.bg(pal.hover).text_color(pal.hover_text))
                        .child("Clear search")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.field.update(cx, |field, cx| field.set_text("", window, cx));
                            this.set_query(String::new(), cx);
                        })),
                )
                .into_any_element()
        } else {
            let entity = cx.entity();
            list(self.list.clone(), move |row, _, cx| entity.update(cx, |this, cx| {
                let pal = Pal::new(cx);
                this.render_row(row, &pal, cx)
            }))
            .size_full()
            .pb(px(18.))
            .into_any_element()
        };
        div()
            .id("outline-pane")
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(pal.sidebar)
            .text_color(pal.text)
            .font_family(UI_FONT)
            .text_size(px(13.))
            .line_height(relative(1.5))
            .on_action(cx.listener(|this, _: &OutlineDown, _, cx| this.move_focus(|this, at| Some(at.map_or(0, |a| (a + 1).min(this.rows.len().saturating_sub(1)))).filter(|_| !this.rows.is_empty()), cx)))
            .on_action(cx.listener(|this, _: &OutlineUp, _, cx| this.move_focus(|this, at| Some(at.map_or(0, |a| a.saturating_sub(1))).filter(|_| !this.rows.is_empty()), cx)))
            .on_action(cx.listener(|this, _: &OutlineHome, _, cx| this.move_focus(|this, _| (!this.rows.is_empty()).then_some(0), cx)))
            .on_action(cx.listener(|this, _: &OutlineEnd, _, cx| this.move_focus(|this, _| this.rows.len().checked_sub(1), cx)))
            .on_action(cx.listener(|this, _: &OutlineRight, _, cx| {
                let Some(index) = this.focused_row else { return };
                let filter = this.outline.matching(&this.query);
                if this.outline.has_children(index, filter.as_ref()) && !this.expanded(index) {
                    this.toggle(index, cx);
                } else if let Some(&child) = this.outline.headings[index].children.iter().find(|c| this.rows.iter().any(|(i, _)| i == *c)) {
                    this.move_focus(|this, _| this.rows.iter().position(|(i, _)| *i == child), cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OutlineLeft, _, cx| {
                let Some(index) = this.focused_row else { return };
                let filter = this.outline.matching(&this.query);
                if this.outline.has_children(index, filter.as_ref()) && this.expanded(index) {
                    this.toggle(index, cx);
                } else if let Some(parent) = this.outline.headings[index].parent {
                    this.move_focus(|this, _| this.rows.iter().position(|(i, _)| *i == parent), cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OutlineEnter, _, cx| {
                if let Some(index) = this.focused_row {
                    this.jump(index, true, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OutlineSpace, _, cx| {
                if let Some(index) = this.focused_row {
                    this.jump(index, false, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OutlineSearch, window, cx| super::field::focus(&this.field, window, cx)))
            .child(toolbar)
            .child(self.render_depth(&pal, cx))
            .child(div().flex_1().min_h_0().child(body))
    }
}
