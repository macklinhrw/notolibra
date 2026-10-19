//! The block chooser: `chooseBlock`'s modal (src/blocks/BlockPicker.tsx),
//! styled as `.block-picker*` in src/blocks/blocks.css (dark theme). A title
//! per kind, the search field, the scopes (All notes, Open notes, This note),
//! the results with their location, highlighted match, path and child count,
//! the preview, and the footer's status and key hints.
//!
//! Searches run 80 ms after the last change, off the UI thread, over the
//! vault index (`crate::block_index`) with the editor's live text for the
//! open note. The block at the insertion point is left out. The chooser
//! reports its choice (or none) through [`PickerEvent`]; the editor makes the
//! reference.

use crate::block_index::{self, Hit, LIMIT, Page, Snapshot};
use gpui_kit::component::input::{Enter, Escape, IndentInline, Input, InputEvent, InputState, MoveDown, MoveUp, OutdentInline};
use gpui_kit::component::{Sizable as _, Size};
use crate::icons;
use gpui_kit::{prelude::FluentBuilder as _, *};
use note_model::blocks::ReferenceKind;
use note_model::palette::Var;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// The palette roles the chooser uses (`crate::appearance`), read as each
/// render starts.
#[derive(Clone, Copy)]
struct Pal {
    /// `--pane`.
    pane: Hsla,
    /// `--border`.
    border: Hsla,
    /// `--text`.
    text: Hsla,
    /// `--muted`.
    muted: Hsla,
    /// `--accent`.
    accent: Hsla,
    /// `--accent-soft`.
    accent_soft: Hsla,
    /// `--note-surface`.
    surface: Hsla,
    /// `--hover` and `--hover-text` (the generic `button:hover`).
    hover: Hsla,
    hover_text: Hsla,
}

impl Pal {
    fn new(cx: &App) -> Pal {
        let c = crate::appearance::colors(cx);
        Pal {
            pane: c[Var::Pane],
            border: c[Var::Border],
            text: c[Var::Text],
            muted: c[Var::Muted],
            accent: c[Var::Accent],
            accent_soft: c[Var::AccentSoft],
            surface: c[Var::NoteSurface],
            hover: c[Var::Hover],
            hover_text: c[Var::HoverText],
        }
    }
}
/// `.block-picker`'s `font: 14px/1.5 var(--font-interface, system-ui)`.
const UI_FONT: &str = ".SystemUIFont";
/// The results' and preview's height (`.block-picker-results`).
const BODY_HEIGHT: f32 = 340.;
/// The search's debounce.
const DEBOUNCE: Duration = Duration::from_millis(80);

/// `labels`: the dialog's title per kind.
fn title(kind: ReferenceKind) -> &'static str {
    match kind {
        ReferenceKind::Reference => "Reference a block",
        ReferenceKind::Embed => "Embed a block",
        ReferenceKind::Quote => "Copy a quote",
    }
}

/// The preview's note on what the kind inserts.
fn description(kind: ReferenceKind) -> &'static str {
    match kind {
        ReferenceKind::Quote => "An independent copy, with a link back to its source.",
        ReferenceKind::Embed => "Shows the source branch. Edit here to update the original.",
        ReferenceKind::Reference => "A live view of this block. Changes in the source appear here.",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    All,
    Open,
    Current,
}

const SCOPES: [(Scope, &str); 3] = [(Scope::All, "All notes"), (Scope::Open, "Open notes"), (Scope::Current, "This note")];

/// The dialog's focusable controls in document order, which Tab walks and
/// wraps (`input,button:not(:disabled),[tabindex="0"]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Close,
    Input,
    Scope(usize),
    Result(usize),
}

/// `finish(hit)`: the chosen block, or none when cancelled.
pub enum PickerEvent {
    Finish(Option<Hit>),
}

impl EventEmitter<PickerEvent> for BlockPicker {}

/// Electron's modal dialogs' backdrop (`#0007`) and shadow (`0 18px 70px
/// #0008`), the same in every theme: the block chooser and the ⌘K palette.
pub(crate) const DIALOG_BACKDROP: u32 = 0x00000077;
pub(crate) const DIALOG_SHADOW: u32 = 0x00000088;

pub struct BlockPicker {
    /// The theme's roles at the last render.
    pal: Pal,
    kind: ReferenceKind,
    /// The open note, from the editor's text (`path` and the draft).
    live: Arc<Page>,
    /// The insertion point in the open note's body (`position`).
    position: Option<usize>,
    input: Entity<InputState>,
    focus_handle: FocusHandle,
    /// The control that has focus while the dialog itself (not the search
    /// field) is focused, and whether the keyboard put it there
    /// (`:focus-visible`).
    control: Control,
    keyboard: bool,
    scope: Scope,
    hits: Vec<Hit>,
    selected: usize,
    busy: bool,
    error: Option<String>,
    snapshot: Option<Arc<Snapshot>>,
    /// The debounce ran out before the index was ready.
    due: bool,
    search: Option<Task<()>>,
    list: ScrollHandle,
    finished: bool,
    _subscription: Subscription,
}

impl BlockPicker {
    pub fn new(
        kind: ReferenceKind,
        root: PathBuf,
        live: Arc<Page>,
        position: Option<usize>,
        initial: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Redraw with a new theme while open (`crate::appearance`).
        cx.observe_global::<crate::appearance::Appearance>(|_, cx| cx.notify()).detach();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search for a passage…").default_value(initial.to_owned()));
        let subscription = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, _, cx| {
            if let InputEvent::Change = event {
                this.schedule_search(cx);
            }
        });
        // Bring the index up to date (a stat of every note once it exists).
        let refresh = cx.background_executor().spawn(async move { block_index::refresh(&root) });
        cx.spawn(async move |this, cx| {
            let snapshot = refresh.await;
            let _ = this.update(cx, |this, cx| {
                this.snapshot = Some(snapshot);
                if this.due {
                    this.run_search(cx);
                }
            });
        })
        .detach();
        let mut picker = BlockPicker {
            pal: Pal::new(cx),
            kind,
            live,
            position,
            input,
            focus_handle: cx.focus_handle(),
            control: Control::Input,
            keyboard: false,
            scope: Scope::All,
            hits: Vec::new(),
            selected: 0,
            busy: true,
            error: None,
            snapshot: None,
            due: false,
            search: None,
            list: ScrollHandle::new(),
            finished: false,
            _subscription: subscription,
        };
        picker.schedule_search(cx);
        picker
    }

    /// Focuses the search field (`input.current?.focus()`).
    pub fn focus_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.control = Control::Input;
        self.input.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    pub fn query(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    /// Whether a search is pending or running, for verification runs.
    pub fn busy(&self) -> bool {
        self.busy
    }

    pub fn hits(&self) -> &[Hit] {
        &self.hits
    }

    /// The query or scope changed: searching again after the debounce.
    fn schedule_search(&mut self, cx: &mut Context<Self>) {
        self.busy = true;
        self.error = None;
        self.due = false;
        self.search = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DEBOUNCE).await;
            let _ = this.update(cx, |this, cx| this.run_search(cx));
        }));
        cx.notify();
    }

    fn run_search(&mut self, cx: &mut Context<Self>) {
        let Some(snapshot) = self.snapshot.clone() else {
            self.due = true;
            return;
        };
        self.due = false;
        let live = self.live.clone();
        let query = self.query(cx);
        let scoped = self.scope != Scope::All;
        let (position, path) = (self.position, self.live.path.clone());
        let task = cx.background_executor().spawn(async move {
            // The native app has one note pane: its note is the open notes.
            let paths = [live.path.as_str()];
            let hits = snapshot.search(Some(&live), &query, scoped.then_some(&paths[..]), LIMIT);
            // Not the block the reference would be inserted into.
            hits.into_iter()
                .filter(|hit| hit.path() != path || position.is_none_or(|at| !(hit.block().from <= at && at <= hit.block().to)))
                .collect::<Vec<_>>()
        });
        self.search = Some(cx.spawn(async move |this, cx| {
            let hits = task.await;
            let _ = this.update(cx, |this, cx| {
                this.hits = hits;
                this.selected = 0;
                this.busy = false;
                this.list.scroll_to_item(0);
                cx.notify();
            });
        }));
    }

    fn finish(&mut self, hit: Option<Hit>, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.finished, true) {
            return;
        }
        self.search = None;
        cx.emit(PickerEvent::Finish(hit));
    }

    fn choose(&mut self, index: usize, cx: &mut Context<Self>) {
        if !self.busy
            && let Some(hit) = self.hits.get(index).cloned()
        {
            self.finish(Some(hit), cx);
        }
    }

    fn move_selection(&mut self, down: bool, cx: &mut Context<Self>) {
        let last = self.hits.len().saturating_sub(1);
        self.selected = if down { (self.selected + 1).min(last) } else { self.selected.saturating_sub(1) };
        self.list.scroll_to_item(self.selected);
        cx.notify();
    }

    fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        if self.scope != scope {
            self.scope = scope;
            self.schedule_search(cx);
        }
    }

    fn controls(&self) -> Vec<Control> {
        let mut controls = vec![Control::Close, Control::Input, Control::Scope(0), Control::Scope(1), Control::Scope(2)];
        controls.extend((0..self.hits.len()).map(Control::Result));
        controls
    }

    /// Tab and Shift-Tab: the next or previous control, wrapping at the ends
    /// (the dialog's focus trap).
    fn cycle(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let controls = self.controls();
        let current = if self.input.read(cx).focus_handle(cx).is_focused(window) { Control::Input } else { self.control };
        let at = controls.iter().position(|c| *c == current).unwrap_or(1);
        let next = if back { (at + controls.len() - 1) % controls.len() } else { (at + 1) % controls.len() };
        self.focus_control(controls[next], true, window, cx);
    }

    fn focus_control(&mut self, control: Control, keyboard: bool, window: &mut Window, cx: &mut Context<Self>) {
        if control == Control::Input {
            self.focus_input(window, cx);
            return;
        }
        self.control = control;
        self.keyboard = keyboard;
        // A result's `onFocus` selects it.
        if let Control::Result(index) = control {
            self.selected = index;
            self.list.scroll_to_item(index);
        }
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    /// Keys while a button has focus: Escape, Tab, Enter and Space press it,
    /// and arrows move the selection from a result.
    fn button_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus_handle.is_focused(window) {
            return;
        }
        let keystroke = &event.keystroke;
        let shift = keystroke.modifiers.shift;
        match keystroke.key.as_str() {
            "escape" => self.finish(None, cx),
            "tab" => self.cycle(shift, window, cx),
            "enter" | "space" => match self.control {
                Control::Close => self.finish(None, cx),
                Control::Scope(index) => self.set_scope(SCOPES[index].0, cx),
                Control::Result(index) => self.choose(index, cx),
                Control::Input => {}
            },
            "up" | "down" if matches!(self.control, Control::Result(_)) => self.move_selection(keystroke.key == "down", cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn ring(&self, control: Control, radius: f32, window: &Window) -> Option<Div> {
        let pal = self.pal;
        // `button:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px }`.
        (self.keyboard && self.control == control && self.focus_handle.is_focused(window)).then(|| {
            div().absolute().top(px(-4.)).left(px(-4.)).right(px(-4.)).bottom(px(-4.)).border_2().border_color(pal.accent).rounded(px(radius + 4.))
        })
    }

    fn render_result(&self, index: usize, hit: &Hit, query: &str, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.pal;
        let block = hit.block();
        let mut location = hit.title().to_owned();
        if !block.context.is_empty() {
            location.push_str(" › ");
            location.push_str(&block.context.join(" › "));
        }
        let mut path = hit.path().to_owned();
        if block.children > 0 {
            path.push_str(&format!(" · {} child {}", block.children, if block.children == 1 { "block" } else { "blocks" }));
        }
        let (text, mark) = highlighted(&block.text, query);
        let text = StyledText::new(text).with_highlights(mark.map(|range| {
            // `.block-picker mark { background: #b7a24438 }` in every theme.
            (range, HighlightStyle { background_color: Some(rgba(0xb7a24438).into()), ..Default::default() })
        }));
        let small = |s: String| div().text_size(px(11.)).line_height(px(16.5)).opacity(0.6).truncate().max_w_full().child(s);
        div()
            .id(("block-result", index))
            .relative()
            .flex()
            .flex_col()
            .gap(px(3.))
            .w_full()
            .p(px(10.))
            .rounded(px(4.))
            .cursor_pointer()
            .when(index == self.selected, |row| row.bg(pal.accent_soft))
            // The generic `button:hover` ties with `[aria-selected=true]` and
            // comes later, so the row under the pointer shows `--hover`.
            .hover(move |row| row.bg(pal.hover).text_color(pal.hover_text))
            // `onMouseEnter` selects.
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.selected != index {
                    this.selected = index;
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.focus_control(Control::Result(index), false, window, cx);
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.choose(index, cx)))
            .child(small(location))
            .child(div().line_clamp(2).text_ellipsis().child(text))
            .child(small(path))
            .children(self.ring(Control::Result(index), 4., window))
            .into_any_element()
    }

    fn render_preview(&self) -> AnyElement {
        let pal = self.pal;
        let note = |text: &'static str| div().my(px(12.)).text_size(px(12.)).line_height(px(18.)).text_color(pal.muted).child(text);
        let Some(hit) = self.hits.get(self.selected) else {
            return note("Choose a passage to preview it.").into_any_element();
        };
        div()
            .flex()
            .flex_col()
            .child(div().text_size(px(11.67)).line_height(px(17.5)).child(hit.title().to_owned()))
            .child(markdown_preview(&hit.block().text))
            .child(note(description(self.kind)))
            .into_any_element()
    }
}

/// `Match`: the first case-insensitive occurrence of the whole query,
/// marked. Whitespace runs show as one space, as the HTML collapses them.
fn highlighted(text: &str, query: &str) -> (String, Option<std::ops::Range<usize>>) {
    let collapse = |s: &str| {
        let mut out = String::with_capacity(s.len());
        let mut space = false;
        for ch in s.chars() {
            if ch.is_whitespace() {
                space = true;
            } else {
                if space {
                    out.push(' ');
                }
                space = false;
                out.push(ch);
            }
        }
        if space {
            out.push(' ');
        }
        out
    };
    // `toLocaleLowerCase` keeps offsets only when lowercasing keeps lengths.
    let lowered = text.to_lowercase();
    let needle = query.to_lowercase();
    let found = (!query.is_empty() && lowered.len() == text.len())
        .then(|| lowered.find(&needle))
        .flatten()
        .map(|at| at..at + needle.len())
        .filter(|r| text.is_char_boundary(r.start) && text.is_char_boundary(r.end));
    let Some(range) = found else { return (collapse(text).trim().to_owned(), None) };
    let before = collapse(&text[..range.start]);
    let before = before.trim_start();
    let marked = collapse(&text[range.clone()]);
    let after = collapse(&text[range.end..]);
    (format!("{before}{marked}{}", after.trim_end()), Some(before.len()..before.len() + marked.len()))
}

/// The preview's Markdown (`MarkdownView`, `.block-picker-preview>.markdown`:
/// 14px/1.6, paragraphs 12px apart): paragraphs as text, fenced code in
/// monospace.
fn markdown_preview(text: &str) -> AnyElement {
    let mut paragraphs = Vec::new();
    for part in text.split("\n\n").filter(|p| !p.trim().is_empty()) {
        let fenced = part.trim_start().starts_with("```") || part.trim_start().starts_with("~~~");
        let element = if fenced {
            let lines: Vec<&str> = part.lines().collect();
            let code = lines.get(1..lines.len().saturating_sub(1).max(1)).map(|l| l.join("\n")).unwrap_or_default();
            div().font_family("SF Mono").text_size(px(13.)).whitespace_normal().child(code)
        } else {
            let joined: Vec<&str> = part.lines().map(str::trim).collect();
            div().child(joined.join(" "))
        };
        paragraphs.push(element.mb(px(12.)));
    }
    div().py(px(10.)).text_size(px(14.)).line_height(px(22.4)).children(paragraphs).into_any_element()
}

impl Focusable for BlockPicker {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for BlockPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The helpers below read these.
        self.pal = Pal::new(cx);
        let pal = self.pal;
        let viewport = window.viewport_size();
        let query = self.query(cx);
        let width = (viewport.width - px(48.)).min(px(880.)).max(px(0.));
        let inner = width - px(2.);
        let results_width = inner * (1.2 / 2.2);
        // `BlockPicker.tsx` asks for 18px and 13px icons, but the `svg` rule
        // draws all three at 16px.
        let icon = |name: &str| icons::icon(name, icons::DEFAULT, pal.text);

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .pt(px(14.))
            .px(px(18.))
            .pb(px(10.))
            .child(div().text_size(px(16.)).line_height(px(24.)).font_weight(FontWeight::SEMIBOLD).child(title(self.kind)))
            .child(
                div()
                    .id("block-picker-close")
                    .relative()
                    .flex()
                    .p(px(5.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.hover).text_color(pal.hover_text))
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.focus_control(Control::Close, false, window, cx);
                    }))
                    .on_click(cx.listener(|this, _, _, cx| this.finish(None, cx)))
                    .child(icon("x"))
                    .children(self.ring(Control::Close, 6., window)),
            );

        let search = div()
            .id("block-picker-search")
            .flex()
            .items_center()
            .gap(px(10.))
            .mx(px(18.))
            .px(px(12.))
            .py(px(9.5))
            .border_1()
            .border_color(pal.accent)
            .rounded(px(6.))
            .bg(pal.surface)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.focus_input(window, cx);
            }))
            .child(icon("search"))
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.input).appearance(false).with_size(Size::XSmall).w_full().px_0().py_0().text_size(px(14.)).line_height(px(21.)),
                ),
            );

        let scopes = div().flex().gap(px(6.)).px(px(18.)).py(px(12.)).children(SCOPES.iter().enumerate().map(|(index, (scope, label))| {
            let pressed = self.scope == *scope;
            let scope = *scope;
            div()
                .id(("block-picker-scope", index))
                .relative()
                .px(px(10.))
                .py(px(4.))
                .rounded(px(4.))
                .cursor_pointer()
                .text_color(if pressed { pal.accent } else { pal.muted })
                .when(pressed, |s| s.bg(pal.accent_soft))
                // `button:hover` (`--hover`, `--hover-text`) wins here too.
                .hover(move |s| s.bg(pal.hover).text_color(pal.hover_text))
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.focus_control(Control::Scope(index), false, window, cx);
                }))
                .on_click(cx.listener(move |this, _, _, cx| this.set_scope(scope, cx)))
                .child(*label)
                .children(self.ring(Control::Scope(index), 4., window))
        }));

        let results: Vec<AnyElement> = if let Some(error) = &self.error {
            vec![div().p(px(20.)).my(px(14.)).text_color(pal.muted).child(error.clone()).into_any_element()]
        } else if self.hits.is_empty() {
            let message = if self.busy { "Searching blocks…" } else { "No matching blocks. Try a few words from the passage." };
            vec![div().p(px(20.)).my(px(14.)).text_color(pal.muted).child(message).into_any_element()]
        } else {
            let hits = self.hits.clone();
            hits.iter().enumerate().map(|(index, hit)| self.render_result(index, hit, &query, window, cx)).collect()
        };

        let body = div()
            .flex()
            .flex_1()
            .min_h_0()
            .border_t_1()
            .border_color(pal.border)
            .child(
                div()
                    .id("block-results")
                    .w(results_width)
                    .h(px(BODY_HEIGHT))
                    .p(px(6.))
                    .overflow_y_scroll()
                    .track_scroll(&self.list)
                    .children(results),
            )
            .child(
                div()
                    .id("block-picker-preview")
                    .flex_1()
                    .min_w_0()
                    .max_h(px(BODY_HEIGHT))
                    .p(px(16.))
                    .border_l_1()
                    .border_color(pal.border)
                    .overflow_y_scroll()
                    .child(self.render_preview()),
            );

        let count = self.hits.len();
        let status = if self.busy {
            "Searching…".to_owned()
        } else {
            format!("{count}{} {}", if count == LIMIT { "+" } else { "" }, if count == 1 { "block" } else { "blocks" })
        };
        let footer = div()
            .flex()
            .justify_between()
            .px(px(18.))
            .py(px(9.))
            .border_t_1()
            .border_color(pal.border)
            .text_size(px(11.))
            .line_height(px(16.5))
            .text_color(pal.muted)
            .child(div().flex().items_center().gap(px(6.)).child(status))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child("↑↓ Choose")
                    .child(icons::icon("corner-down-left", icons::DEFAULT, pal.muted))
                    .child("Insert · Esc Cancel"),
            );

        let panel = div()
            .id("block-picker")
            .key_context("BlockPicker")
            .track_focus(&self.focus_handle)
            .w(width)
            .max_h(viewport.height * 0.76)
            .flex()
            .flex_col()
            .bg(pal.pane)
            .border_1()
            .border_color(pal.border)
            .rounded(px(12.))
            // `box-shadow: 0 18px 70px #0008`, in every theme.
            .shadow(vec![BoxShadow::new(px(0.), px(18.), rgba(DIALOG_SHADOW).into()).blur_radius(px(70.))])
            .text_color(pal.text)
            .font_family(UI_FONT)
            .text_size(px(14.))
            .line_height(px(21.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                cx.stop_propagation();
                this.move_selection(true, cx);
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                cx.stop_propagation();
                this.move_selection(false, cx);
            }))
            .capture_action(cx.listener(|this, _: &Enter, _, cx| {
                cx.stop_propagation();
                let index = this.selected;
                this.choose(index, cx);
            }))
            .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                cx.stop_propagation();
                this.finish(None, cx);
            }))
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                cx.stop_propagation();
                this.cycle(false, window, cx);
            }))
            .capture_action(cx.listener(|this, _: &OutdentInline, window, cx| {
                cx.stop_propagation();
                this.cycle(true, window, cx);
            }))
            .on_key_down(cx.listener(Self::button_key))
            .child(header)
            .child(search)
            .child(scopes)
            .child(body)
            .child(footer);

        let backdrop = div()
            .id("block-picker-backdrop")
            .occlude()
            .w(viewport.width)
            .h(viewport.height)
            // `.block-picker-backdrop { background: #0007 }`, in every theme.
            .bg(rgba(DIALOG_BACKDROP))
            .flex()
            .justify_center()
            .items_start()
            .pt(viewport.height * 0.12)
            .px(px(24.))
            .pb(px(24.))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.finish(None, cx)))
            .child(panel);
        deferred(anchored().position(point(px(0.), px(0.))).child(backdrop)).with_priority(2)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would shadow the standard one.
    use super::highlighted;

    #[test]
    fn marks_the_whole_query() {
        assert_eq!(highlighted("A quiet River", "river"), ("A quiet River".into(), Some(8..13)));
        assert_eq!(highlighted("Line one\nline  two", "one line"), ("Line one line two".into(), None));
        assert_eq!(highlighted("x\n  River  y", "river"), ("x River y".into(), Some(2..7)));
        assert_eq!(highlighted("abc", ""), ("abc".into(), None));
        assert_eq!(highlighted("quiet river", "river quiet"), ("quiet river".into(), None));
    }
}
