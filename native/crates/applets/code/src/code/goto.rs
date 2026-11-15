//! Go to line (⌃G, as VS Code on macOS): a small field at the top of the
//! editor. `42` goes to line 42, `42:7` to its 7th column; the field shows
//! the current line and the file's length as its hint. Enter goes, Escape
//! goes back to where the cursor was.

use super::editor::CodeEditor;
use code_model::Selection;
use gpui_kit::*;
use ui::{InputEscape, InputEvent, InputState};

const CONTEXT: &str = "CodeGoToLine";

pub enum GoToEvent {
    /// Line and column, 1-based (the column optional).
    Go(usize, Option<usize>),
    /// The field's text changed: the line to preview.
    Preview(usize),
    Close,
}

impl EventEmitter<GoToEvent> for GoToLine {}

pub struct GoToLine {
    field: Entity<InputState>,
    lines: usize,
    _subscription: Subscription,
}

/// `42`, `42:7` or `42,7` as a line and column.
pub fn parse(text: &str) -> Option<(usize, Option<usize>)> {
    let text = text.trim();
    let mut parts = text.splitn(2, [':', ',']);
    let line = parts.next()?.trim().parse::<usize>().ok()?;
    let column = parts.next().and_then(|c| c.trim().parse::<usize>().ok());
    Some((line, column))
}

impl GoToLine {
    pub fn new(current: usize, lines: usize, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(format!("Line 1–{lines} (now {current}), or line:column")));
        let subscription = cx.subscribe_in(&field, window, |this, field, event: &InputEvent, _, cx| match event {
            InputEvent::Change => {
                if let Some((line, _)) = parse(&field.read(cx).value()) {
                    cx.emit(GoToEvent::Preview(line.clamp(1, this.lines)));
                }
            }
            InputEvent::PressEnter { .. } => match parse(&field.read(cx).value()) {
                Some((line, column)) => cx.emit(GoToEvent::Go(line.clamp(1, this.lines), column)),
                None => cx.emit(GoToEvent::Close),
            },
            _ => {}
        });
        GoToLine { field, lines, _subscription: subscription }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |state, cx| state.focus(window, cx));
    }

    pub fn set_for_test(&self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |state, cx| state.set_value(text.to_owned(), window, cx));
    }
}

impl Render for GoToLine {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *::ui::colors(cx);
        let family = SharedString::from(crate::code::MONO);
        ::ui::floating_surface(&c)
            .id("code-goto-line")
            .key_context(CONTEXT)
            .occlude()
            .on_action(cx.listener(|_, _: &InputEscape, _, cx| cx.emit(GoToEvent::Close)))
            // The field passes Enter on (it submits forms); it isn't the editor's newline.
            .on_action(|_: &super::editor::Newline, _, _| {})
            .p(px(5.))
            .child(::ui::TextField::new(&self.field).xsmall().input_text_size(px(12.5)).font_family(family).leading_icon("hash"))
    }
}

/// The editor's side: the open bar and where the cursor was.
#[derive(Default)]
pub struct GoToState {
    pub bar: Option<Entity<GoToLine>>,
    /// The selections and scroll before the bar opened, for Escape.
    pub before: Option<(Vec<Selection>, Point<Pixels>)>,
    _subscription: Option<Subscription>,
}

impl CodeEditor {
    /// ⌃G: opens the bar (or focuses it).
    pub(super) fn open_go_to_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(bar) = &self.goto.bar {
            bar.update(cx, |bar, cx| bar.focus(window, cx));
            return;
        }
        let (current, _, _) = self.position();
        let lines = self.rope().len_lines();
        let bar = cx.new(|cx| GoToLine::new(current, lines, window, cx));
        self.goto.before = Some((self.selections(), self.scroll));
        self.goto._subscription = Some(cx.subscribe_in(&bar, window, |this, _, event: &GoToEvent, window, cx| match event {
            GoToEvent::Preview(line) => this.go_to_line(*line, None, cx),
            GoToEvent::Go(line, column) => {
                this.go_to_line(*line, *column, cx);
                this.goto.before = None;
                this.close_go_to_line(window, cx);
            }
            GoToEvent::Close => {
                if let Some((selections, scroll)) = this.goto.before.take() {
                    this.set_selections(selections, false, cx);
                    this.scroll = scroll;
                }
                this.close_go_to_line(window, cx);
            }
        }));
        bar.update(cx, |bar, cx| bar.focus(window, cx));
        self.goto.bar = Some(bar);
        cx.notify();
    }

    fn close_go_to_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.goto.bar = None;
        self.goto._subscription = None;
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    /// The cursor to a line (1-based) and column (1-based, in characters;
    /// else the line's first non-blank character), centred on screen.
    pub(super) fn go_to_line(&mut self, line: usize, column: Option<usize>, cx: &mut Context<Self>) {
        let rope = self.rope().clone();
        let row = line.saturating_sub(1).min(rope.len_lines() - 1);
        let text = code_model::Text::line(&rope, row);
        let start = code_model::Text::line_start(&rope, row);
        let offset = match column {
            Some(column) => start + text.char_indices().nth(column.saturating_sub(1)).map_or(text.len(), |(at, _)| at),
            None => start + (text.len() - text.trim_start().len()),
        };
        self.set_selections(vec![Selection::cursor(offset)], false, cx);
        self.center_on(offset, cx);
    }

    /// Scrolls so `offset`'s row is in the middle of the view.
    pub(super) fn center_on(&mut self, offset: usize, cx: &mut Context<Self>) {
        let Some(metrics) = self.metrics else {
            self.autoscroll = true;
            return;
        };
        let (_, y) = self.offset_position(offset, cx);
        let max = self.max_scroll();
        self.scroll.y = (y - self.bounds.size.height / 2. + metrics.line_height / 2.).clamp(px(0.), max.y);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_lines_and_columns() {
        assert_eq!(super::parse("42"), Some((42, None)));
        assert_eq!(super::parse(" 7:3 "), Some((7, Some(3))));
        assert_eq!(super::parse("7,3"), Some((7, Some(3))));
        assert_eq!(super::parse("x"), None);
    }
}
