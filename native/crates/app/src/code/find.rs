//! Find and replace (`src/code/editor/findbar.ts`): a small bar at the top
//! right of the editor. Matches come from `editor_core::search` (the note
//! editor's search, `@codemirror/search`'s semantics) and are drawn as
//! decorations; the nearest one is selected as you type; Replace All is one
//! undo step.

use super::editor::CodeEditor;
use editor_core::search::SearchQuery;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Escape as InputEscape, Input, InputEvent, InputState};
use gpui_kit::{prelude::FluentBuilder as _, *};
use note_model::palette::Var;
use std::time::Duration;

/// `findMatches`' limit.
const LIMIT: usize = 10_000;

actions!(code_find, [FindPreviousMatch, ReplaceAllMatches, ToggleCase, ToggleWord, ToggleRegex]);

const CONTEXT: &str = "CodeFindBar";

pub fn init(cx: &mut App) {
    let c = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("shift-enter", FindPreviousMatch, c),
        KeyBinding::new("cmd-alt-enter", ReplaceAllMatches, c),
        KeyBinding::new("cmd-alt-c", ToggleCase, c),
        KeyBinding::new("cmd-alt-w", ToggleWord, c),
        KeyBinding::new("cmd-alt-r", ToggleRegex, c),
        KeyBinding::new("cmd-f", super::editor::Find, c),
        KeyBinding::new("cmd-alt-f", super::editor::Replace, c),
        KeyBinding::new("f3", super::editor::FindNext, c),
        KeyBinding::new("cmd-g", super::editor::FindNext, c),
        KeyBinding::new("shift-f3", super::editor::FindPrevious, c),
        KeyBinding::new("cmd-shift-g", super::editor::FindPrevious, c),
    ]);
}

#[derive(Default)]
pub struct FindState {
    pub bar: Option<Entity<FindBar>>,
    pub query: SearchQuery,
    pub matches: Vec<(usize, usize)>,
    pub current: Option<usize>,
    pub error: bool,
    pub truncated: bool,
    /// The text changed while the bar was open: search again soon.
    pub dirty: bool,
    pub task: Option<Task<()>>,
    _subscription: Option<Subscription>,
}

impl FindState {
    pub fn text_changed(&mut self) {
        if self.bar.is_some() {
            self.dirty = true;
        }
    }

    /// Closes the bar, focusing the editor. False when it wasn't open.
    pub fn close(&mut self, window: &mut Window, editor: &FocusHandle, cx: &mut App) -> bool {
        if self.bar.take().is_none() {
            return false;
        }
        self._subscription = None;
        self.matches.clear();
        self.current = None;
        window.focus(editor, cx);
        true
    }

    /// `updateCount`'s text.
    pub fn count(&self) -> String {
        if self.error {
            "Invalid".into()
        } else if self.query.search.is_empty() {
            String::new()
        } else if self.matches.is_empty() {
            "No results".into()
        } else {
            let current = self.current.map_or("?".to_owned(), |i| (i + 1).to_string());
            format!("{current} of {}{}", self.matches.len(), if self.truncated { "+" } else { "" })
        }
    }
}

/// What the bar asks of the editor.
pub enum FindEvent {
    Query(SearchQuery),
    Step(bool),
    ReplaceCurrent,
    ReplaceAll,
    Close,
}

impl EventEmitter<FindEvent> for FindBar {}

pub struct FindBar {
    find: Entity<InputState>,
    replace: Entity<InputState>,
    pub query: SearchQuery,
    pub replacing: bool,
    pub count: String,
    _subscriptions: Vec<Subscription>,
}

impl FindBar {
    fn new(query: SearchQuery, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let find = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("Find");
            state.set_value(query.search.clone(), window, cx);
            state
        });
        let replace = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("Replace");
            state.set_value(query.replace.clone(), window, cx);
            state
        });
        let subscriptions = vec![
            cx.subscribe_in(&find, window, |this, _, event: &InputEvent, _, cx| match event {
                InputEvent::Change => this.commit(cx),
                InputEvent::PressEnter { shift, .. } => cx.emit(FindEvent::Step(!*shift)),
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
            }),
            cx.subscribe_in(&replace, window, |this, _, event: &InputEvent, _, cx| match event {
                InputEvent::Change => this.commit(cx),
                InputEvent::PressEnter { .. } => cx.emit(FindEvent::ReplaceCurrent),
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
            }),
        ];
        FindBar { find, replace, query, replacing: false, count: String::new(), _subscriptions: subscriptions }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.find.update(cx, |state, cx| {
            state.focus(window, cx);
            state.select_all(window, cx);
        });
    }

    fn set_search(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.find.update(cx, |state, cx| state.set_value(text.to_owned(), window, cx));
        self.query.search = text.to_owned();
    }

    pub fn set_replacing(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.replacing = on;
        if on {
            self.replace.update(cx, |state, cx| state.focus(window, cx));
        }
        cx.notify();
    }

    fn commit(&mut self, cx: &mut Context<Self>) {
        let query = SearchQuery { search: self.find.read(cx).value().to_string(), replace: self.replace.read(cx).value().to_string(), ..self.query.clone() };
        if query != self.query {
            self.query = query.clone();
            cx.emit(FindEvent::Query(query));
        }
    }

    fn toggle(&mut self, field: fn(&mut SearchQuery) -> &mut bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut query = self.query.clone();
        let flag = field(&mut query);
        *flag = !*flag;
        self.query = query.clone();
        cx.emit(FindEvent::Query(query));
        self.find.update(cx, |state, cx| state.focus(window, cx));
        cx.notify();
    }

    /// For verification runs: types into the find field.
    pub fn set_find_for_test(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.find.update(cx, |state, cx| state.set_value(text.to_owned(), window, cx));
        self.commit(cx);
    }

    pub fn set_replace_for_test(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.replace.update(cx, |state, cx| state.set_value(text.to_owned(), window, cx));
        self.commit(cx);
    }
}

/// `.find-bar button`: 22 px, rounded, muted, the list hover; pressed
/// toggles take the accent tint.
fn bar_button(id: &'static str, label: &'static str, pressed: bool, mono: bool, text_padding: bool, c: &crate::appearance::Colors, family: &SharedString) -> Stateful<Div> {
    let hover = c[Var::ListHover];
    let text = c[Var::Text];
    div()
        .id(id)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .min_w(px(22.))
        .h(px(22.))
        .px(px(if text_padding { 8. } else { 4. }))
        .rounded(px(4.))
        .text_size(px(if mono { 11. } else { 12. }))
        .when(mono, |b| b.font_family(family.clone()))
        .text_color(if pressed { text } else { c[Var::Muted] })
        .when(pressed, |b| b.bg(mix(c[Var::Accent], 0.28)))
        .cursor_pointer()
        .hover(move |s| s.bg(hover).text_color(text))
        .child(label)
}

/// `color-mix(in srgb, <color> <amount>, transparent)`.
pub fn mix(color: Hsla, amount: f32) -> Hsla {
    Hsla { a: color.a * amount, ..color }
}

impl Render for FindBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = crate::appearance::colors(cx).clone();
        let family = SharedString::from(crate::code::MONO);
        let entity = cx.entity();
        let emit = |event: fn() -> FindEvent| {
            let entity = entity.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| entity.update(cx, |_, cx| cx.emit(event()))
        };
        // `.find-bar input`: 24 px, 12.5 px editor font, 6 px padding, a
        // 1 px control border that turns accent when focused (no ring).
        let field = |state: &Entity<InputState>| {
            let focused = state.read(cx).focus_handle(cx).is_focused(window);
            div().flex_1().min_w_0().h(px(24.)).child(
                Input::new(state)
                    .small()
                    .focus_bordered(false)
                    .h(px(24.))
                    .px(px(6.))
                    .rounded(px(4.))
                    .bg(c[Var::NoteSurface])
                    .text_color(c[Var::NoteText])
                    .text_size(px(12.5))
                    .font_family(family.clone())
                    .border_color(if focused { c[Var::Accent] } else { c[Var::ControlBorder] }),
            )
        };
        let toggles = [
            ("find-case", "Aa", self.query.case_sensitive, (|q: &mut SearchQuery| &mut q.case_sensitive) as fn(&mut SearchQuery) -> &mut bool),
            ("find-word", "ab", self.query.whole_word, |q: &mut SearchQuery| &mut q.whole_word),
            ("find-regex", ".*", self.query.regexp, |q: &mut SearchQuery| &mut q.regexp),
        ];
        let row = || div().flex().gap(px(3.)).items_center();
        let mut find_row = row().child(
            bar_button("find-expand", "›", self.replacing, false, false, &c, &family).on_click(cx.listener(|this, _, window, cx| {
                let on = !this.replacing;
                this.set_replacing(on, window, cx);
            })),
        );
        find_row = find_row.child(field(&self.find));
        for (id, label, pressed, toggle) in toggles {
            find_row = find_row.child(bar_button(id, label, pressed, true, false, &c, &family).on_click(cx.listener(move |this, _, window, cx| this.toggle(toggle, window, cx))));
        }
        find_row = find_row
            .child(div().flex_none().min_w(px(58.)).px(px(4.)).text_size(px(11.5)).text_color(c[Var::Muted]).text_center().whitespace_nowrap().child(self.count.clone()))
            .child(bar_button("find-previous", "↑", false, false, false, &c, &family).on_click(emit(|| FindEvent::Step(false))))
            .child(bar_button("find-next", "↓", false, false, false, &c, &family).on_click(emit(|| FindEvent::Step(true))))
            .child(bar_button("find-close", "×", false, false, false, &c, &family).on_click(emit(|| FindEvent::Close)));
        let mut bar = div()
            .id("code-find-bar")
            .key_context(CONTEXT)
            .occlude()
            .on_action(cx.listener(|_, _: &InputEscape, _, cx| cx.emit(FindEvent::Close)))
            .on_action(cx.listener(|_, _: &FindPreviousMatch, _, cx| cx.emit(FindEvent::Step(false))))
            .on_action(cx.listener(|_, _: &ReplaceAllMatches, _, cx| cx.emit(FindEvent::ReplaceAll)))
            .on_action(cx.listener(|this, _: &ToggleCase, window, cx| this.toggle(|q| &mut q.case_sensitive, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleWord, window, cx| this.toggle(|q| &mut q.whole_word, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleRegex, window, cx| this.toggle(|q| &mut q.regexp, window, cx)))
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(5.))
            .bg(c[Var::Sidebar])
            .text_color(c[Var::Text])
            .border_1()
            .border_color(c[Var::ControlBorder])
            .rounded(px(6.))
            .shadow(vec![BoxShadow { color: hsla(0., 0., 0., 0.3), offset: point(px(0.), px(8.)), blur_radius: px(24.), spread_radius: px(0.), inset: false }])
            .text_size(px(12.))
            .child(find_row);
        if self.replacing {
            bar = bar.child(
                row()
                    .child(field(&self.replace))
                    .child(bar_button("find-replace", "Replace", false, false, true, &c, &family).on_click(emit(|| FindEvent::ReplaceCurrent)))
                    .child(bar_button("find-replace-all", "All", false, false, true, &c, &family).on_click(emit(|| FindEvent::ReplaceAll))),
            );
        }
        bar
    }
}

impl CodeEditor {
    /// Opens (or refocuses) the bar, seeded with a one-line selection.
    pub(super) fn open_find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        let primary = self.primary();
        let selected = self.rope().byte_slice(primary.start()..primary.end()).to_string();
        let seed = (!selected.is_empty() && !selected.contains('\n')).then_some(selected);
        if self.find.bar.is_none() {
            let query = SearchQuery { search: seed.clone().unwrap_or_else(|| self.find.query.search.clone()), ..self.find.query.clone() };
            let bar = cx.new(|cx| FindBar::new(query.clone(), window, cx));
            self.find.query = query;
            self.find._subscription = Some(cx.subscribe_in(&bar, window, |this, _, event: &FindEvent, window, cx| match event {
                FindEvent::Query(query) => {
                    this.find.query = query.clone();
                    this.search(true, cx);
                }
                FindEvent::Step(forward) => this.find_step(*forward, window, cx),
                FindEvent::ReplaceCurrent => this.replace_current(window, cx),
                FindEvent::ReplaceAll => this.replace_all(cx),
                FindEvent::Close => {
                    let handle = this.focus_handle.clone();
                    this.find.close(window, &handle, cx);
                    cx.notify();
                }
            }));
            self.find.bar = Some(bar);
        } else if let Some(seed) = seed {
            self.find.query.search = seed.clone();
            if let Some(bar) = &self.find.bar {
                bar.update(cx, |bar, cx| bar.set_search(&seed, window, cx));
            }
        }
        if let Some(bar) = self.find.bar.clone() {
            bar.update(cx, |bar, cx| {
                if replace {
                    bar.set_replacing(true, window, cx);
                }
                if !replace {
                    bar.focus(window, cx);
                }
            });
        }
        self.search(true, cx);
    }

    /// Searches again; with `move_to_nearest`, selects the match nearest the
    /// cursor.
    pub(super) fn search(&mut self, move_to_nearest: bool, cx: &mut Context<Self>) {
        self.find.dirty = false;
        let query = self.find.query.clone();
        self.find.error = query.regexp && !query.search.is_empty() && !query.valid();
        let len = self.rope().len_bytes();
        let mut matches = if query.valid() { query.highlight(&self.state, 0, len) } else { Vec::new() };
        matches.retain(|(from, to)| to > from && *to <= len);
        self.find.truncated = matches.len() > LIMIT;
        matches.truncate(LIMIT);
        self.find.matches = matches;
        let primary = self.primary();
        if move_to_nearest && !self.find.matches.is_empty() {
            let index = nearest(&self.find.matches, primary.start());
            self.select_match(index, cx);
        } else {
            self.find.current = self.selected_match();
        }
        self.update_count(cx);
        cx.notify();
    }

    fn selected_match(&self) -> Option<usize> {
        let primary = self.primary();
        self.find.matches.iter().position(|&(from, to)| from == primary.start() && to == primary.end())
    }

    fn select_match(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(&(from, to)) = self.find.matches.get(index) else { return };
        self.find.current = Some(index);
        self.set_selections(vec![code_model::Selection::new(from, to)], true, cx);
        self.update_count(cx);
    }

    fn update_count(&mut self, cx: &mut Context<Self>) {
        let count = self.find.count();
        if let Some(bar) = &self.find.bar {
            bar.update(cx, |bar, cx| {
                if bar.count != count {
                    bar.count = count;
                    cx.notify();
                }
            });
        }
    }

    /// Find again (F3, ⌘G), opening the bar first if the query is empty.
    pub(super) fn find_step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.bar.is_none() && self.find.query.search.is_empty() {
            self.open_find(false, window, cx);
            return;
        }
        if self.find.bar.is_none() {
            self.open_find(false, window, cx);
        }
        if self.find.dirty {
            self.search(false, cx);
        }
        if self.find.matches.is_empty() {
            return;
        }
        let primary = self.primary();
        let index = if forward {
            nearest(&self.find.matches, if self.selected_match().is_some() { primary.end() } else { primary.start() })
        } else {
            previous(&self.find.matches, primary.start())
        };
        self.select_match(index, cx);
    }

    /// Replaces the selected match and moves to the next; with nothing
    /// selected, just finds the next.
    fn replace_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.dirty {
            self.search(false, cx);
        }
        let Some(index) = self.selected_match() else {
            self.find_step(true, window, cx);
            return;
        };
        let (from, to) = self.find.matches[index];
        let query = self.find.query.clone();
        let text = if query.regexp {
            match query.next_match(&self.state, from, from) {
                Some(found) => query.replacement(&found),
                None => return,
            }
        } else {
            query.replacement(&match query.next_match(&self.state, from, from) {
                Some(found) => found,
                None => return,
            })
        };
        let after = from + text.len();
        self.commit(vec![code_model::Edit { start: from, end: to, text }], vec![code_model::Selection::cursor(after)], true, cx);
        self.search(false, cx);
        if !self.find.matches.is_empty() {
            let next = nearest(&self.find.matches, after);
            self.select_match(next, cx);
        }
    }

    /// Replaces every match, as one undo step.
    fn replace_all(&mut self, cx: &mut Context<Self>) {
        if self.find.matches.is_empty() {
            return;
        }
        let query = self.find.query.clone();
        let mut edits = Vec::new();
        let mut at = 0;
        while let Some(found) = query.next_match(&self.state, at, at) {
            if found.from < at || found.to <= found.from || edits.len() >= LIMIT {
                break;
            }
            edits.push(code_model::Edit { start: found.from, end: found.to, text: query.replacement(&found) });
            at = found.to;
        }
        let edits = code_model::tidy_edits(&edits);
        let selections = self.selections().iter().map(|s| code_model::Selection::cursor(code_model::map_offset(&edits, s.head, code_model::Bias::After))).collect();
        self.commit(edits, selections, true, cx);
        self.search(false, cx);
    }

    /// The matches over `start..end`, and which is current, for drawing.
    pub(super) fn find_matches_in(&self, start: usize, end: usize) -> Vec<((usize, usize), bool)> {
        if self.find.bar.is_none() {
            return Vec::new();
        }
        let first = self.find.matches.partition_point(|&(_, to)| to <= start);
        self.find.matches[first..].iter().enumerate().take_while(|(_, (from, _))| *from < end).map(|(i, m)| (*m, Some(first + i) == self.find.current)).collect()
    }

    /// The text changed under an open bar: search again after 120 ms.
    pub(super) fn schedule_find_refresh(&mut self, cx: &mut Context<Self>) {
        if !self.find.dirty || self.find.task.is_some() {
            return;
        }
        self.find.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(120)).await;
            let _ = this.update(cx, |this, cx| {
                this.find.task = None;
                if this.find.dirty {
                    this.search(false, cx);
                }
            });
        }));
    }

    pub fn find_bar_for_test(&self) -> Option<Entity<FindBar>> {
        self.find.bar.clone()
    }

    pub fn find_count_for_test(&self) -> String {
        self.find.count()
    }
}

/// `nearestMatch`: the first match at or after `offset`, wrapping.
fn nearest(matches: &[(usize, usize)], offset: usize) -> usize {
    let index = matches.partition_point(|&(from, _)| from < offset);
    if index < matches.len() { index } else { 0 }
}

/// `previousMatch`: the last match starting before `offset`, wrapping.
fn previous(matches: &[(usize, usize)], offset: usize) -> usize {
    matches.iter().rposition(|&(from, _)| from < offset).unwrap_or(matches.len().saturating_sub(1))
}
