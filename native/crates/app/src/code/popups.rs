//! The editor's popups: completion (`completion.ts`, `filter.ts`), hover
//! (`hover.ts`), signature help (`signature.ts`) and snippet tabstops
//! (`snippet-session.ts`). Nothing here waits on a server: requests run in
//! the background and their answers are carried to the text as it is when
//! they arrive; typing never blocks.

use super::editor::{CodeEditor, Command, is_word};
use code_lsp::{Bias, Patch, Status, Trigger};
use code_model::{Rankable, Selection, Text as _};
use gpui_kit::*;
use std::time::Duration;

/// `MAX_ROWS`.
const MAX_ROWS: usize = 120;

/// `LETTERS`: a completion kind's badge.
pub fn kind_letter(kind: Option<&str>) -> &'static str {
    match kind.unwrap_or("text") {
        "method" => "m",
        "function" => "ƒ",
        "constructor" => "c",
        "field" => "f",
        "variable" | "value" => "v",
        "class" => "C",
        "interface" => "I",
        "module" => "M",
        "property" => "p",
        "unit" => "u",
        "enum" => "E",
        "keyword" => "k",
        "snippet" => "s",
        "color" => "#",
        "file" => "F",
        "reference" => "r",
        "folder" => "D",
        "enum-member" => "e",
        "constant" => "K",
        "struct" => "S",
        "event" => "ev",
        "operator" => "±",
        "type-parameter" => "T",
        _ => "a",
    }
}

/// One suggestion, its edit in offsets valid at the list's version.
#[derive(Clone, Debug)]
pub struct Item {
    pub label: String,
    pub kind: Option<&'static str>,
    pub detail: Option<String>,
    pub documentation: Option<String>,
    pub filter_text: String,
    pub sort_text: String,
    pub preselect: bool,
    pub start: usize,
    pub text: String,
    pub snippet: bool,
    pub additional: Vec<code_lsp::Edit>,
}

impl Rankable for Item {
    fn label(&self) -> &str {
        &self.label
    }
    fn filter_text(&self) -> &str {
        &self.filter_text
    }
    fn sort_text(&self) -> &str {
        &self.sort_text
    }
}

/// An item with its place in the list, for ranking.
struct Indexed<'a> {
    index: usize,
    item: &'a Item,
}

impl Rankable for Indexed<'_> {
    fn label(&self) -> &str {
        &self.item.label
    }
    fn filter_text(&self) -> &str {
        &self.item.filter_text
    }
    fn sort_text(&self) -> &str {
        &self.item.sort_text
    }
}

/// An open completion list (`Session`).
pub struct Session {
    /// Where the word being completed began (now).
    pub word_start: usize,
    pub items: Vec<Item>,
    /// The version the items' offsets are valid in.
    pub version: u64,
    pub incomplete: bool,
    pub typed: Option<String>,
    pub filtered: Vec<usize>,
    pub selected: usize,
}

#[derive(Default)]
pub struct Completion {
    pub session: Option<Session>,
    pub task: Option<Task<()>>,
    /// The cursor moved: check the word on the next frame.
    pub stale: bool,
    /// The list's scroll, which follows the selected row (`completion.ts`).
    pub scroll: ScrollHandle,
}

impl Completion {
    pub fn visible(&self) -> bool {
        self.session.as_ref().is_some_and(|s| !s.filtered.is_empty())
    }

    pub fn close(&mut self) {
        self.task = None;
        self.session = None;
    }

    pub fn cursor_moved(&mut self) {
        if self.session.is_some() {
            self.stale = true;
        }
    }
}

/// The hover popup: problems at the pointer, then the server's text.
#[derive(Default)]
pub struct Hover {
    pub offset: Option<usize>,
    pub problems: Vec<String>,
    pub info: Option<String>,
    pub task: Option<Task<()>>,
}

impl Hover {
    pub fn hide(&mut self) {
        self.task = None;
        self.offset = None;
        self.problems.clear();
        self.info = None;
    }

    pub fn visible(&self) -> bool {
        self.offset.is_some() && (!self.problems.is_empty() || self.info.is_some())
    }
}

/// The parameter hint above a call.
#[derive(Default)]
pub struct Signature {
    pub active: bool,
    pub help: Option<code_lsp::SignatureHelp>,
    pub task: Option<Task<()>>,
}

impl Signature {
    pub fn close(&mut self) {
        self.active = false;
        self.help = None;
        self.task = None;
    }

    /// Escape: closes the hint, if it is showing.
    pub fn dismiss(&mut self) -> bool {
        let was = self.active || self.help.is_some();
        self.close();
        was
    }
}

/// Tabstops of an inserted snippet, visited with Tab.
pub struct SnippetSession {
    pub stops: Vec<(usize, usize)>,
    pub index: usize,
}

impl SnippetSession {
    /// Carries the stops through an edit.
    pub fn map(&mut self, patches: &[Patch]) {
        for stop in &mut self.stops {
            stop.0 = code_lsp::map_offset(stop.0, patches, Bias::Left);
            stop.1 = code_lsp::map_offset(stop.1, patches, Bias::Right).max(stop.0);
        }
    }
}

/// Markdown, just enough for hovers: fenced code blocks and paragraphs, as
/// text. `true` marks code.
pub fn hover_blocks(text: &str) -> Vec<(bool, String)> {
    let mut blocks = Vec::new();
    for (i, part) in split_fences(text).into_iter().enumerate() {
        let trimmed = part.trim();
        if !trimmed.is_empty() {
            blocks.push((i % 2 == 1, trimmed.to_owned()));
        }
    }
    blocks
}

/// `text.split(/```\w*\n?/)`.
fn split_fences(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("```") {
        parts.push(rest[..at].to_owned());
        let mut after = &rest[at + 3..];
        let word = after.chars().take_while(|c| c.is_alphanumeric() || *c == '_').map(char::len_utf8).sum::<usize>();
        after = &after[word..];
        after = after.strip_prefix('\n').unwrap_or(after);
        rest = after;
    }
    parts.push(rest.to_owned());
    parts
}

impl CodeEditor {
    /// Start of the identifier ending at `offset`.
    fn word_start_before(&self, offset: usize) -> usize {
        let rope = self.rope();
        let (row, column) = rope.point_at(offset);
        let line = code_model::Text::line(rope, row);
        let mut at = column;
        while let Some(ch) = line[..at].chars().next_back() {
            if !is_word(ch) {
                break;
            }
            at -= ch.len_utf8();
        }
        code_model::Text::line_start(rope, row) + at
    }

    /// The user typed `ch`: open, keep or close the list.
    pub(super) fn completion_typed(&mut self, ch: char, triggers: &[String], cx: &mut Context<Self>) {
        if is_word(ch) {
            if let Some(session) = &self.completion.session {
                if session.incomplete {
                    self.schedule_completion(Trigger::Incomplete, Duration::from_millis(60), false, cx);
                }
                return;
            }
            self.schedule_completion(Trigger::Invoked, Duration::from_millis(70), false, cx);
            return;
        }
        if triggers.iter().any(|t| t.chars().next() == Some(ch) && t.chars().count() == 1) {
            self.schedule_completion(Trigger::Character(ch.to_string()), Duration::ZERO, false, cx);
        } else {
            self.completion.close();
        }
    }

    /// ⌃Space.
    pub(super) fn invoke_completion(&mut self, cx: &mut Context<Self>) {
        self.schedule_completion(Trigger::Invoked, Duration::ZERO, true, cx);
    }

    fn schedule_completion(&mut self, trigger: Trigger, delay: Duration, manual: bool, cx: &mut Context<Self>) {
        self.completion.task = Some(cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let request = this.update(cx, |this, cx| this.start_completion(trigger, manual, cx)).ok().flatten();
            let Some((request, start, local)) = request else { return };
            let answer = match request {
                Some(request) => request.await,
                None => None,
            };
            let _ = this.update(cx, |this, cx| this.finish_completion(answer, start, local, manual, cx));
        }));
    }

    /// The word so far and the request to send, or nothing to do.
    #[allow(clippy::type_complexity)]
    fn start_completion(
        &mut self,
        trigger: Trigger,
        manual: bool,
        cx: &mut Context<Self>,
    ) -> Option<(Option<std::pin::Pin<Box<dyn std::future::Future<Output = Option<code_lsp::Versioned<code_lsp::CompletionList>>>>>>, usize, bool)> {
        if self.plain || self.selections().len() != 1 {
            self.completion.close();
            cx.notify();
            return None;
        }
        let head = self.primary().head;
        let start = self.word_start_before(head);
        let word = self.rope().byte_slice(start..head).to_string();
        // Automatic completion starts with a name, not a number.
        if !manual && trigger == Trigger::Invoked && (word.is_empty() || word.starts_with(|c: char| c.is_ascii_digit())) {
            self.completion.close();
            cx.notify();
            return None;
        }
        let status = self.server_status(cx);
        let language = self.language(cx).id;
        match status {
            Status::Ready | Status::Starting => {
                let request = self.completion_request(head, trigger, cx)?;
                Some((Some(Box::pin(request)), start, false))
            }
            _ if !matches!(trigger, Trigger::Character(_)) && language != "plaintext" => Some((None, start, true)),
            _ => None,
        }
    }

    fn finish_completion(&mut self, answer: Option<code_lsp::Versioned<code_lsp::CompletionList>>, start: usize, local: bool, manual: bool, cx: &mut Context<Self>) {
        let head = self.primary().head;
        let version = self.document.read(cx).version();
        let (items, incomplete, list_version) = if local {
            let typed = self.rope().byte_slice(start..head.max(start)).to_string();
            let words = code_model::word_candidates(&self.rope().to_string(), &typed, head);
            let items = words
                .into_iter()
                .map(|word| Item {
                    label: word.clone(),
                    kind: Some("text"),
                    detail: None,
                    documentation: None,
                    filter_text: word.clone(),
                    sort_text: word.clone(),
                    preselect: false,
                    start,
                    text: word,
                    snippet: false,
                    additional: Vec::new(),
                })
                .collect::<Vec<_>>();
            (items, false, version)
        } else {
            let Some(answer) = answer else {
                if manual || self.completion.session.is_some() {
                    self.completion.close();
                    cx.notify();
                }
                return;
            };
            let items = answer
                .value
                .items
                .into_iter()
                .map(|item| Item {
                    label: item.label,
                    kind: item.kind,
                    detail: item.detail,
                    documentation: item.documentation,
                    filter_text: item.filter_text,
                    sort_text: item.sort_text,
                    preselect: item.preselect,
                    start: item.edit.start,
                    text: item.edit.text,
                    snippet: item.snippet,
                    additional: item.additional_edits,
                })
                .collect::<Vec<_>>();
            (items, answer.value.incomplete, answer.version)
        };
        // The cursor may have moved on while we waited.
        if items.is_empty() || head < start {
            if manual || self.completion.session.is_some() {
                self.completion.close();
                cx.notify();
            }
            return;
        }
        self.completion.session = Some(Session { word_start: start, items, version: list_version, incomplete, typed: None, filtered: Vec::new(), selected: 0 });
        self.refilter(cx);
    }

    /// The cursor or text changed: keep the list only while the cursor is
    /// still in the word.
    pub(super) fn refilter(&mut self, cx: &mut Context<Self>) {
        self.completion.stale = false;
        let head = self.primary().head;
        let single = self.selections().len() == 1;
        let Some(session) = self.completion.session.as_mut() else { return };
        let typed = if head >= session.word_start { self.state.doc().rope().byte_slice(session.word_start..head).to_string() } else { String::new() };
        if head < session.word_start || !single || !typed.chars().all(is_word) {
            self.completion.close();
            cx.notify();
            return;
        }
        if session.typed.as_deref() != Some(typed.as_str()) {
            let indexed: Vec<Indexed<'_>> = session.items.iter().enumerate().map(|(index, item)| Indexed { index, item }).collect();
            session.filtered = code_model::rank_completions(&indexed, &typed).into_iter().take(MAX_ROWS).map(|ranked| ranked.index).collect();
            let preselected = if typed.is_empty() { session.filtered.iter().position(|&i| session.items[i].preselect) } else { None };
            session.selected = preselected.unwrap_or(0);
            session.typed = Some(typed);
            self.completion.scroll.scroll_to_item(session.selected);
            cx.notify();
        }
    }

    /// A key while the list is open (`handle`). Returns true when used.
    pub(super) fn completion_key(&mut self, command: Command, cx: &mut Context<Self>) -> bool {
        if self.completion.stale {
            self.refilter(cx);
        }
        if !self.completion.visible() {
            return false;
        }
        let session = self.completion.session.as_mut().unwrap();
        let count = session.filtered.len();
        let mut step = |by: isize, wrap: bool| {
            session.selected = if wrap {
                ((session.selected as isize + by).rem_euclid(count as isize)) as usize
            } else {
                (session.selected as isize + by).clamp(0, count as isize - 1) as usize
            };
        };
        match command {
            Command::Up => step(-1, true),
            Command::Down => step(1, true),
            Command::PageUp => step(-8, false),
            Command::PageDown => step(8, false),
            Command::Newline | Command::Tab => {
                let index = session.filtered[session.selected];
                let item = session.items[index].clone();
                let version = session.version;
                self.accept(item, version, cx);
                return true;
            }
            Command::SingleCursor => self.completion.close(),
            _ => return false,
        }
        if let Some(session) = self.completion.session.as_ref() {
            self.completion.scroll.scroll_to_item(session.selected);
        }
        cx.notify();
        true
    }

    /// Applies a suggestion: from where its edit starts to the cursor, plus
    /// any extra edits, as one undo step.
    pub(super) fn accept(&mut self, item: Item, version: u64, cx: &mut Context<Self>) {
        self.completion.close();
        let head = self.primary().head;
        let Some(start) = self.carry(item.start, version, Bias::Left, cx) else { return };
        let start = start.min(head);
        let indent = self.indent(cx);
        let mut text = item.text.clone();
        let mut snippet = None;
        if item.snippet {
            let rope = self.rope();
            let line = code_model::Text::line(rope, rope.byte_to_line(start));
            let expanded = code_model::expand_snippet(&text, &code_model::SnippetOptions { indent: code_model::leading_whitespace(&line).to_owned(), unit: code_model::indent_unit(indent), ..Default::default() });
            text = expanded.text.clone();
            snippet = Some(expanded);
        }
        let mut extras: Vec<code_model::Edit> = item
            .additional
            .iter()
            .filter_map(|edit| {
                let from = self.carry(edit.start, version, Bias::Left, cx)?;
                let to = self.carry(edit.end, version, Bias::Right, cx)?.max(from);
                (to <= start || from >= head).then(|| code_model::Edit { start: from, end: to, text: edit.text.clone() })
            })
            .collect();
        let main = code_model::Edit { start, end: head, text: text.clone() };
        extras.push(main.clone());
        let edits = code_model::tidy_edits(&extras);
        // Where the text lands, after extra edits before it moved it.
        let at = edits.iter().take_while(|e| **e != main).fold(start as isize, |at, e| at + e.text.len() as isize - (e.end - e.start) as isize) as usize;
        let (cursor, stops) = match &snippet {
            Some(snippet) => {
                let stops: Vec<(usize, usize)> = snippet.stops.iter().map(|s| (at + s.start, at + s.end)).collect();
                (stops[0], Some(stops))
            }
            None => ((at + text.len(), at + text.len()), None),
        };
        self.commit(edits, vec![Selection::new(cursor.0, cursor.1)], true, cx);
        self.snippet = stops.filter(|stops| stops.len() > 1).map(|stops| super::popups::SnippetSession { stops, index: 0 });
        // A call just opened may want its signature.
        let before = self.rope().byte_slice(self.primary().head.saturating_sub(1)..self.primary().head).to_string();
        if let Some(ch) = before.chars().next()
            && !is_word(ch)
        {
            self.typed_hooks(ch, cx);
        }
    }

    /// Tab in a snippet: the next stop. False when there is no session.
    pub(super) fn snippet_next(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(session) = self.snippet.as_mut() else { return false };
        session.index += 1;
        let Some(&(start, end)) = session.stops.get(session.index) else {
            self.snippet = None;
            return false;
        };
        if session.index + 1 >= session.stops.len() {
            self.snippet = None;
        }
        self.set_selections(vec![Selection::new(start, end)], true, cx);
        true
    }

    // Hover.

    /// The pointer rests at `offset`: problems there and the server's text,
    /// after 400 ms.
    pub(super) fn schedule_hover(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.plain || self.hover.offset == Some(offset) {
            return;
        }
        let was = self.hover.visible();
        self.hover.hide();
        if was {
            cx.notify();
        }
        self.hover.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(400)).await;
            let request = this
                .update(cx, |this, cx| {
                    let document = this.document.read(cx);
                    let problems: Vec<String> = document.problems.iter().filter(|p| p.start <= offset && offset <= p.end).map(|p| p.message.clone()).collect();
                    let request = document.languages().map(|l| l.hover(&document.path, offset));
                    (problems, request)
                })
                .ok();
            let Some((problems, request)) = request else { return };
            let info = match request {
                Some(request) => request.await,
                None => None,
            };
            let _ = this.update(cx, |this, cx| {
                if problems.is_empty() && info.is_none() {
                    return;
                }
                this.hover.offset = Some(offset);
                this.hover.problems = problems;
                this.hover.info = info;
                cx.notify();
            });
        }));
    }

    // Signature help.

    pub(super) fn open_signature(&mut self, cx: &mut Context<Self>) {
        self.signature.active = true;
        self.schedule_signature(Duration::ZERO, cx);
    }

    pub(super) fn schedule_signature(&mut self, delay: Duration, cx: &mut Context<Self>) {
        self.signature.task = Some(cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let request = this
                .update(cx, |this, cx| {
                    let head = this.primary().head;
                    let rope = this.rope();
                    let from = rope.line_to_byte(rope.byte_to_line(head.saturating_sub(4000)));
                    let text = rope.byte_slice(from..head).to_string();
                    let language = this.language(cx).id;
                    let status = this.server_status(cx);
                    if this.selections().len() != 1 || code_model::open_call(&text, text.len(), language).is_none() || !matches!(status, Status::Ready | Status::Starting) {
                        this.signature.close();
                        cx.notify();
                        return None;
                    }
                    let document = this.document.read(cx);
                    document.languages().map(|l| l.signature_help(&document.path, head))
                })
                .ok()
                .flatten();
            let Some(request) = request else { return };
            let help = request.await;
            let _ = this.update(cx, |this, cx| {
                match help {
                    Some(help) => this.signature.help = Some(help),
                    None => this.signature.close(),
                }
                cx.notify();
            });
        }));
    }

    /// For verification runs: the labels in the open list, best first.
    pub fn completion_labels_for_test(&self) -> Option<Vec<String>> {
        let session = self.completion.session.as_ref()?;
        Some(session.filtered.iter().map(|&i| session.items[i].label.clone()).collect())
    }

    pub fn hover_for_test(&self) -> Option<(Vec<String>, Option<String>)> {
        self.hover.visible().then(|| (self.hover.problems.clone(), self.hover.info.clone()))
    }

    pub fn hover_at_for_test(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.schedule_hover(offset, cx);
    }
}

