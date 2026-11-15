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
    pub docs_markdown: bool,
    pub deprecated: bool,
    /// As the server sent it, while its docs can still be filled in.
    pub unresolved: Option<serde_json::Value>,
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

/// Docs text as a structured doc.
pub fn markup_doc(text: &str, markdown: bool, source: hover_docs::Source, language: &str) -> hover_docs::Doc {
    // Python servers send signature and completion docstrings as plain
    // text: still a docstring (Google, NumPy, reST), read as Pyright's are.
    if !markdown && language == "python" && matches!(source, hover_docs::Source::Ty | hover_docs::Source::Pyright) {
        return hover_docs::from_markup(&hover_docs::Markup::Markdown(text.to_owned()), hover_docs::Source::Pyright, language);
    }
    let markup = if markdown { hover_docs::Markup::Markdown(text.to_owned()) } else { hover_docs::Markup::PlainText(text.to_owned()) };
    hover_docs::from_markup(&markup, source, language)
}

/// A completion item's docs: its detail as the signature (unless the docs
/// carry one), then its documentation.
fn completion_doc(item: &Item, source: hover_docs::Source, language: &str) -> Option<std::rc::Rc<hover_docs::Doc>> {
    let mut doc = item.documentation.as_deref().map(|text| markup_doc(text, item.docs_markdown, source, language)).unwrap_or_default();
    if doc.signature.is_none()
        && let Some(detail) = item.detail.as_ref().filter(|d| !d.trim().is_empty())
    {
        doc.signature = Some(hover_docs::CodeBlock { language: language.to_owned(), text: detail.trim().to_owned() });
    }
    if let Some(signature) = doc.signature.clone() {
        hover_docs::fill_parameter_types(&mut doc, &signature);
    }
    (!doc.is_empty()).then(|| std::rc::Rc::new(doc))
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
    /// Whose doc conventions the docs follow, and the code's language.
    pub source: hover_docs::Source,
    pub language: &'static str,
    /// The selected item's docs, structured (item index, its docs).
    pub doc: Option<(usize, Option<std::rc::Rc<hover_docs::Doc>>)>,
    /// Opened by typing a name (not ⌃Space or a trigger character): it
    /// closes when the word is deleted or nothing matches.
    pub by_typing: bool,
}

#[derive(Default)]
pub struct Completion {
    pub session: Option<Session>,
    pub task: Option<Task<()>>,
    /// The cursor moved: check the word on the next frame.
    pub stale: bool,
    /// The list's scroll, which follows the selected row (`completion.ts`).
    pub scroll: ScrollHandle,
    /// The docs pane's scroll.
    pub docs_scroll: ScrollHandle,
    /// Escape closed the list in the word starting here: typing on in it
    /// doesn't reopen it (⌃Space, a trigger character or a new word does).
    pub suppressed: Option<usize>,
    /// Filling in the selected item's docs (`completionItem/resolve`).
    pub resolve: Option<Task<()>>,
    /// The request on its way was started by typing a name.
    pub opening_by_typing: bool,
    /// Where the list and its docs were last drawn (window coordinates).
    pub drawn: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    pub docs_drawn: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
}

impl Completion {
    pub fn visible(&self) -> bool {
        self.session.as_ref().is_some_and(|s| !s.filtered.is_empty())
    }

    pub fn close(&mut self) {
        self.task = None;
        self.resolve = None;
        self.session = None;
        self.drawn.set(None);
        self.docs_drawn.set(None);
    }

    pub fn cursor_moved(&mut self) {
        if self.session.is_some() {
            self.stale = true;
        }
    }
}

/// A problem as the hover shows it.
#[derive(Clone, Debug)]
pub struct HoverProblem {
    pub severity: code_lsp::Severity,
    pub message: String,
    /// The server or linter, and the rule's code (`Pyright (reportX)`).
    pub source: Option<String>,
}

/// A piece of the server's hover text.
#[derive(Clone, Debug)]
pub enum HoverBlock {
    /// A fenced code block, with its colours.
    Code { text: String, highlights: Vec<(std::ops::Range<usize>, code_highlight::TokenClass)> },
    /// A paragraph of Markdown (inline code, bold and links are styled).
    Text(String),
    /// `---`.
    Rule,
}

/// The hover popup: problems at the pointer, then the server's text.
#[derive(Default)]
pub struct Hover {
    pub offset: Option<usize>,
    pub problems: Vec<HoverProblem>,
    pub info: Option<String>,
    pub blocks: Vec<HoverBlock>,
    /// The server's docs, structured (`hover_docs`; drawn by `super::docs_view`).
    pub doc: Option<hover_docs::Doc>,
    pub task: Option<Task<()>>,
    /// Opened from the keyboard (F8): stays until the cursor moves or Esc.
    pub sticky: bool,
    /// Where the popup was drawn: the pointer may move onto it.
    pub bounds: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    pub scroll: ScrollHandle,
    /// The word a hover is being fetched for (its timer isn't restarted
    /// while the pointer stays in it).
    pub pending: Option<std::ops::Range<usize>>,
    /// While a popup shows and the pointer has left its word: the grace
    /// before the popup reacts (`HIDING_DELAY`).
    pub grace: Option<Task<()>>,
    /// The pointer's last window position.
    pub pointer: Option<Point<Pixels>>,
    /// The pointer's closest distance to the popup so far (moving closer
    /// keeps it open).
    pub closest: Option<f32>,
}

/// Typing a name waits this long for a pause before asking for completions
/// (one request per burst; nvim-cmp's 60 ms, between VS Code's 10 ms and
/// Helix's 250 ms).
pub const COMPLETION_DEBOUNCE: Duration = Duration::from_millis(60);
/// Signature help waits this long after a trigger or an edit (VS Code's).
pub const SIGNATURE_DEBOUNCE: Duration = Duration::from_millis(120);

/// How long the pointer rests on a word before its hover shows; the
/// server is asked halfway (VS Code's `editor.hover.delay` and Zed's
/// `hover_popover_delay`, both 300 ms).
pub const HOVER_DELAY: Duration = Duration::from_millis(300);
/// How long a showing hover waits once the pointer leaves its word before
/// it closes and follows the pointer (VS Code's `editor.hover.hidingDelay`,
/// Zed's `hover_popover_hiding_delay`, both 300 ms).
pub const HIDING_DELAY: Duration = Duration::from_millis(300);

impl Hover {
    pub fn hide(&mut self) {
        self.task = None;
        self.pending = None;
        self.grace = None;
        self.closest = None;
        self.offset = None;
        self.problems.clear();
        self.info = None;
        self.blocks.clear();
        self.doc = None;
        self.sticky = false;
        self.bounds.set(None);
    }

    pub fn visible(&self) -> bool {
        self.offset.is_some() && (!self.problems.is_empty() || self.info.is_some())
    }

    /// Whether the pointer is heading for the popup: nearer to it than it
    /// has been since it showed (Zed's `is_mouse_getting_closer`).
    pub fn getting_closer(&mut self, position: Point<Pixels>) -> bool {
        let Some(b) = self.bounds.get() else { return false };
        let dx = (f32::from(b.left()) - f32::from(position.x)).max(0.).max(f32::from(position.x) - f32::from(b.right()));
        let dy = (f32::from(b.top()) - f32::from(position.y)).max(0.).max(f32::from(position.y) - f32::from(b.bottom()));
        let distance = (dx * dx + dy * dy).sqrt();
        let closer = self.closest.is_none_or(|closest| distance < closest - 0.5);
        if closer {
            self.closest = Some(distance);
        }
        closer
    }

    /// Whether a window position is on the popup (or the few pixels
    /// between it and its text), where the pointer keeps it open.
    pub fn contains(&self, position: Point<Pixels>) -> bool {
        self.visible()
            && self.bounds.get().is_some_and(|b| {
                let grown = Bounds::new(point(b.left() - px(4.), b.top() - px(8.)), size(b.size.width + px(8.), b.size.height + px(16.)));
                grown.contains(&position)
            })
    }
}

/// The server's hover Markdown as blocks: fenced code (coloured by its
/// language), rules and paragraphs.
pub fn hover_markdown(text: &str, fallback_language: &str) -> Vec<HoverBlock> {
    let mut blocks = Vec::new();
    let mut paragraph = String::new();
    let flush = |paragraph: &mut String, blocks: &mut Vec<HoverBlock>| {
        let text = paragraph.trim();
        if !text.is_empty() {
            blocks.push(HoverBlock::Text(text.to_owned()));
        }
        paragraph.clear();
    };
    let mut lines = text.lines();
    let mut hard_break = false;
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if let Some(info) = trimmed.strip_prefix("```") {
            flush(&mut paragraph, &mut blocks);
            let mut code = Vec::new();
            for line in lines.by_ref() {
                if line.trim().starts_with("```") {
                    break;
                }
                code.push(line);
            }
            let code = code.join("\n");
            let info = if info.trim().is_empty() { fallback_language } else { info.trim() };
            let info = match info {
                "py" => "python",
                "ts" => "typescript",
                "js" => "javascript",
                "rs" => "rust",
                "c++" => "cpp",
                other => other,
            };
            let highlights =
                code_highlight::language_for_info(info).map(|language| code_highlight::highlight(&language, &code)).unwrap_or_default();
            if !code.trim().is_empty() {
                blocks.push(HoverBlock::Code { text: code, highlights });
            }
        } else if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            flush(&mut paragraph, &mut blocks);
            if !blocks.is_empty() {
                blocks.push(HoverBlock::Rule);
            }
        } else if trimmed.is_empty() {
            flush(&mut paragraph, &mut blocks);
        } else {
            if !paragraph.is_empty() {
                // Lists and headings keep their own lines, as does a line
                // after a hard break; prose joins.
                let starts_item = trimmed.starts_with(['-', '*', '#']) || trimmed.chars().next().is_some_and(|c| c.is_ascii_digit());
                paragraph.push(if starts_item || hard_break { '\n' } else { ' ' });
            }
            // A hard break: two trailing spaces (Pyright's docstrings end
            // each line of an example so) or a backslash.
            let backslash = trimmed.ends_with('\\') && !trimmed.ends_with("\\\\");
            hard_break = line.ends_with("  ") || backslash;
            let trimmed = if backslash { trimmed[..trimmed.len() - 1].trim_end() } else { trimmed };
            paragraph.push_str(&decode_entities(trimmed));
        }
    }
    flush(&mut paragraph, &mut blocks);
    while matches!(blocks.last(), Some(HoverBlock::Rule)) {
        blocks.pop();
    }
    blocks
}

/// HTML entities in hover text as their characters: Pyright indents
/// docstring examples with `&nbsp;` and escapes `<` and `>`.
fn decode_entities(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains('&') {
        return text.into();
    }
    const ENTITIES: [(&str, &str); 7] =
        [("&nbsp;", " "), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&#x27;", "'"), ("&amp;", "&")];
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        match ENTITIES.iter().find(|(entity, _)| rest.starts_with(entity)) {
            Some((entity, character)) => {
                out.push_str(character);
                rest = &rest[entity.len()..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out.into()
}

#[cfg(test)]
mod tests {
    use super::{HoverBlock, hover_markdown};

    fn texts(blocks: &[HoverBlock]) -> Vec<String> {
        blocks.iter().filter_map(|b| if let HoverBlock::Text(t) = b { Some(t.clone()) } else { None }).collect()
    }

    #[test]
    fn pyright_docstring_example_keeps_its_lines_and_indentation() {
        // os.walk's example, as Pyright converts the docstring.
        let markdown = "Example:\n\nimport os  \nfor root, dirs, files in os.walk('python/Lib/email'):  \n&nbsp;&nbsp;&nbsp;&nbsp;print(root, \"consumes\", end=\"\")  \n&nbsp;&nbsp;&nbsp;&nbsp;if 'CVS' in dirs:  \n&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;dirs.remove('CVS')  # don't visit CVS directories";
        let blocks = hover_markdown(markdown, "python");
        assert_eq!(
            texts(&blocks),
            [
                "Example:".to_owned(),
                "import os\nfor root, dirs, files in os.walk('python/Lib/email'):\n    print(root, \"consumes\", end=\"\")\n    if 'CVS' in dirs:\n        dirs.remove('CVS')  # don't visit CVS directories".to_owned(),
            ]
        );
    }

    #[test]
    fn prose_joins_and_entities_decode() {
        let blocks = hover_markdown("Returns a list&lt;int&gt;\nof values &amp; more.\nA line\\\nbroken.", "python");
        assert_eq!(texts(&blocks), ["Returns a list<int> of values & more. A line\nbroken.".to_owned()]);
    }
}

/// A Markdown paragraph as plain text with styled ranges: inline code,
/// bold, and links as their text. Backslash escapes are removed.
pub fn inline_markdown(text: &str) -> (String, Vec<(std::ops::Range<usize>, InlineStyle)>) {
    let mut out = String::with_capacity(text.len());
    let mut styles = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && i + 1 < chars.len() && chars[i + 1].is_ascii_punctuation() {
            out.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if c == '`'
            && let Some(close) = chars[i + 1..].iter().position(|&x| x == '`')
        {
            let start = out.len();
            out.extend(&chars[i + 1..i + 1 + close]);
            styles.push((start..out.len(), InlineStyle::Code));
            i += close + 2;
            continue;
        }
        if c == '*'
            && chars.get(i + 1) == Some(&'*')
            && let Some(close) = (i + 2..chars.len().saturating_sub(1)).find(|&j| chars[j] == '*' && chars[j + 1] == '*')
        {
            let start = out.len();
            out.extend(&chars[i + 2..close]);
            styles.push((start..out.len(), InlineStyle::Bold));
            i = close + 2;
            continue;
        }
        if c == '['
            && let Some(close) = chars[i + 1..].iter().position(|&x| x == ']')
            && chars.get(i + close + 2) == Some(&'(')
            && let Some(end) = chars[i + close + 2..].iter().position(|&x| x == ')')
        {
            let start = out.len();
            out.extend(&chars[i + 1..i + 1 + close]);
            styles.push((start..out.len(), InlineStyle::Link));
            i = i + close + 2 + end + 1;
            continue;
        }
        out.push(c);
        i += 1;
    }
    (out, styles)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineStyle {
    Code,
    Bold,
    Link,
}

/// The parameter hint above a call.
#[derive(Default)]
pub struct Signature {
    pub active: bool,
    pub help: Option<code_lsp::SignatureHelp>,
    /// The signature's docs and the active parameter's, structured.
    pub doc: Option<std::rc::Rc<hover_docs::Doc>>,
    pub parameter_doc: Option<std::rc::Rc<hover_docs::Doc>>,
    pub task: Option<Task<()>>,
    /// Where the hint was last drawn (window coordinates).
    pub drawn: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
}

impl Signature {
    pub fn close(&mut self) {
        self.active = false;
        self.help = None;
        self.doc = None;
        self.parameter_doc = None;
        self.task = None;
        self.drawn.set(None);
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

impl CodeEditor {
    /// Start of the identifier ending at `offset`.
    pub(super) fn word_start_before(&self, offset: usize) -> usize {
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

    /// The user typed `ch`: open, keep or close the list
    /// (docs/research/typing-feedback.md, C2). A name opens it after
    /// [`COMPLETION_DEBOUNCE`], except inside strings and comments (VS Code)
    /// or in a word whose list Escape closed; a server's trigger character
    /// opens it at once (never a space, tab or newline); anything else
    /// closes it.
    pub(super) fn completion_typed(&mut self, ch: char, triggers: &[String], cx: &mut Context<Self>) {
        // Suggestions as you type off: only ⌃Space opens the list (an open
        // one still follows the typing).
        if !super::service::suggestions_enabled(cx) && self.completion.session.is_none() {
            return;
        }
        if is_word(ch) {
            if let Some(session) = &self.completion.session {
                if session.incomplete {
                    self.schedule_completion(Trigger::Incomplete, COMPLETION_DEBOUNCE, false, cx);
                }
                return;
            }
            let start = self.word_start_before(self.primary().head);
            if self.completion.suppressed == Some(start) {
                return;
            }
            self.completion.suppressed = None;
            if self.document.read(cx).in_string_or_comment(start) {
                return;
            }
            self.schedule_completion(Trigger::Invoked, COMPLETION_DEBOUNCE, false, cx);
            return;
        }
        self.completion.suppressed = None;
        if !ch.is_whitespace() && triggers.iter().any(|t| t.chars().next() == Some(ch) && t.chars().count() == 1) {
            self.schedule_completion(Trigger::Character(ch.to_string()), Duration::ZERO, false, cx);
        } else {
            self.completion.close();
        }
    }

    /// ⌃Space.
    pub(super) fn invoke_completion(&mut self, cx: &mut Context<Self>) {
        self.completion.suppressed = None;
        self.schedule_completion(Trigger::Invoked, Duration::ZERO, true, cx);
    }

    fn schedule_completion(&mut self, trigger: Trigger, delay: Duration, manual: bool, cx: &mut Context<Self>) {
        // A re-request keeps the open list's origin.
        if trigger != Trigger::Incomplete {
            self.completion.opening_by_typing = !manual && trigger == Trigger::Invoked;
        }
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
    ) -> Option<(
        Option<std::pin::Pin<Box<dyn std::future::Future<Output = Option<code_lsp::Versioned<code_lsp::CompletionList>>>>>>,
        usize,
        bool,
    )> {
        if !self.language_on() || self.selections().len() != 1 {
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

    fn finish_completion(
        &mut self,
        answer: Option<code_lsp::Versioned<code_lsp::CompletionList>>,
        start: usize,
        local: bool,
        manual: bool,
        cx: &mut Context<Self>,
    ) {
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
                    docs_markdown: false,
                    deprecated: false,
                    unresolved: None,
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
                    docs_markdown: item.docs_markdown,
                    deprecated: item.deprecated,
                    unresolved: item.unresolved,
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
        let (source, language) =
            (hover_docs::Source::from_server_id(self.document.read(cx).lsp_server().unwrap_or("")), self.language(cx).id);
        let by_typing = self.completion.opening_by_typing;
        self.completion.session = Some(Session {
            word_start: start,
            items,
            version: list_version,
            incomplete,
            typed: None,
            filtered: Vec::new(),
            selected: 0,
            source,
            language,
            doc: None,
            by_typing,
        });
        self.refilter(cx);
    }

    /// The cursor or text changed: keep the list only while the cursor is
    /// still in the word.
    pub(super) fn refilter(&mut self, cx: &mut Context<Self>) {
        self.completion.stale = false;
        let head = self.primary().head;
        let single = self.selections().len() == 1;
        let Some(session) = self.completion.session.as_mut() else { return };
        let typed = if head >= session.word_start {
            self.state.doc().rope().byte_slice(session.word_start..head).to_string()
        } else {
            String::new()
        };
        if head < session.word_start || !single || !typed.chars().all(is_word) {
            self.completion.close();
            cx.notify();
            return;
        }
        if session.typed.as_deref() != Some(typed.as_str()) {
            let indexed: Vec<Indexed<'_>> = session.items.iter().enumerate().map(|(index, item)| Indexed { index, item }).collect();
            session.filtered =
                code_model::rank_completions(&indexed, &typed).into_iter().take(MAX_ROWS).map(|ranked| ranked.index).collect();
            // A list typing opened goes when its word is deleted or nothing
            // matches (VS Code); ⌃Space's and a trigger character's stay.
            if session.by_typing && (typed.is_empty() || (session.filtered.is_empty() && !session.incomplete)) {
                self.completion.close();
                cx.notify();
                return;
            }
            let preselected = if typed.is_empty() { session.filtered.iter().position(|&i| session.items[i].preselect) } else { None };
            session.selected = preselected.unwrap_or(0);
            session.typed = Some(typed);
            self.completion.scroll.scroll_to_item(session.selected);
            self.completion_selection_changed(cx);
            cx.notify();
        }
    }

    /// The selected item changed: structure its docs, and ask the server to
    /// fill them in when it sent none.
    pub(super) fn completion_selection_changed(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.completion.session.as_mut() else { return };
        let Some(&index) = session.filtered.get(session.selected) else { return };
        if session.doc.as_ref().is_some_and(|(i, _)| *i == index) {
            return;
        }
        let item = &session.items[index];
        session.doc = Some((index, completion_doc(item, session.source, session.language)));
        self.completion.docs_scroll.set_offset(point(px(0.), px(0.)));
        let Some(raw) = item.unresolved.clone() else {
            self.completion.resolve = None;
            return;
        };
        let version = session.version;
        let Some(request) = self.document.read(cx).lsp_resolve_completion(raw) else { return };
        self.completion.resolve = Some(cx.spawn(async move |this, cx| {
            let resolved = request.await;
            let _ = this.update(cx, |this, cx| {
                let Some(session) = this.completion.session.as_mut().filter(|s| s.version == version) else { return };
                let Some(item) = session.items.get_mut(index) else { return };
                item.unresolved = None;
                if let Some(resolved) = resolved {
                    if item.detail.is_none() {
                        item.detail = resolved.detail;
                    }
                    if let Some((text, markdown)) = resolved.documentation {
                        item.documentation = Some(text);
                        item.docs_markdown = markdown;
                    }
                }
                if session.doc.as_ref().is_some_and(|(i, _)| *i == index) {
                    session.doc = Some((index, completion_doc(&session.items[index], session.source, session.language)));
                }
                cx.notify();
            });
        }));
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
            Command::SingleCursor => {
                // Escape: the list stays closed while this word is typed on.
                self.completion.suppressed = Some(session.word_start);
                self.completion.close();
            }
            _ => return false,
        }
        if let Some(session) = self.completion.session.as_ref() {
            self.completion.scroll.scroll_to_item(session.selected);
        }
        self.completion_selection_changed(cx);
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
            let expanded = code_model::expand_snippet(
                &text,
                &code_model::SnippetOptions {
                    indent: code_model::leading_whitespace(&line).to_owned(),
                    unit: code_model::indent_unit(indent),
                    ..Default::default()
                },
            );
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
        let at =
            edits.iter().take_while(|e| **e != main).fold(start as isize, |at, e| at + e.text.len() as isize - (e.end - e.start) as isize)
                as usize;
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

    /// The pointer moved (over the editor or anywhere in the window), as
    /// VS Code and Zed treat it: a hover starts only over text (a
    /// character, not the blank space past a line's end), after
    /// [`HOVER_DELAY`]; a showing one stays while the pointer is in its word,
    /// on it or heading for it, and otherwise waits [`HIDING_DELAY`] before
    /// it closes and the word then under the pointer starts its own delay.
    pub(super) fn pointer_moved(&mut self, position: Point<Pixels>, over_text: bool, cx: &mut Context<Self>) {
        self.hover.pointer = Some(position);
        if self.hover.sticky {
            return;
        }
        let anchor = if over_text { self.text_offset_at(position, cx) } else { None };
        if self.hover.visible() {
            let same_word = match (anchor, self.hover.offset) {
                (Some(at), Some(shown)) => {
                    let (a, b) = (code_model::movement::word_at(self.rope(), shown), code_model::movement::word_at(self.rope(), at));
                    if a.is_empty() { at == shown } else { a == b }
                }
                _ => false,
            };
            if same_word {
                self.hover.grace = None;
                self.hover.task = None;
                self.hover.pending = None;
                return;
            }
            // Heading for the popup restarts the grace; moving away lets it run out (Zed).
            let closer = self.hover.getting_closer(position);
            if closer || self.hover.grace.is_none() {
                self.hover.grace = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(HIDING_DELAY).await;
                    let _ = this.update(cx, |this, cx| {
                        this.hover.grace = None;
                        let Some(at) = this.hover.pointer else { return };
                        if this.hover.sticky || this.hover.contains(at) {
                            return;
                        }
                        // Back in the shown word.
                        let anchor = this.text_offset_at(at, cx);
                        if let (Some(a), Some(shown)) = (anchor, this.hover.offset) {
                            let word = code_model::movement::word_at(this.rope(), shown);
                            if a == shown || (!word.is_empty() && word.contains(&a)) {
                                return;
                            }
                        }
                        this.hover.hide();
                        cx.notify();
                        if let Some(offset) = anchor {
                            this.schedule_hover(offset, cx);
                        }
                    });
                }));
            }
            return;
        }
        match anchor {
            Some(offset) => self.schedule_hover(offset, cx),
            None => {
                self.hover.task = None;
                self.hover.pending = None;
            }
        }
    }

    /// The pointer rests at `offset`: problems there and the server's text,
    /// after [`HOVER_DELAY`], the server asked halfway.
    pub(super) fn schedule_hover(&mut self, offset: usize, cx: &mut Context<Self>) {
        if !self.language_on() || self.hover.sticky || self.hover.offset == Some(offset) {
            return;
        }
        // Still in the word being fetched: its timer runs on.
        let word = code_model::movement::word_at(self.rope(), offset);
        if self.hover.task.is_some() && !word.is_empty() && self.hover.pending.as_ref() == Some(&word) {
            return;
        }
        self.hover.pending = Some(word);
        // Still over the same word: nothing new to ask.
        if let Some(shown) = self.hover.offset.filter(|_| self.hover.visible()) {
            let (a, b) = (code_model::movement::word_at(self.rope(), shown), code_model::movement::word_at(self.rope(), offset));
            if !a.is_empty() && a == b {
                return;
            }
        }
        // A popup already showing stays until the new answer (or nothing)
        // arrives, so moving across text doesn't flicker it.
        self.hover.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HOVER_DELAY / 2).await;
            let request = this
                .update(cx, |this, cx| {
                    let document = this.document.read(cx);
                    let problems: Vec<HoverProblem> = document
                        .problems
                        .iter()
                        .filter(|p| p.start <= offset && offset <= p.end.max(p.start + 1))
                        .map(|p| HoverProblem { severity: p.severity, message: p.message.clone(), source: p.source.clone() })
                        .collect();
                    let request = document.lsp_hover(offset);
                    (problems, request, document.language.id)
                })
                .ok();
            let Some((problems, request, language)) = request else { return };
            let rest = cx.background_executor().timer(HOVER_DELAY / 2);
            let reply = match request {
                Some(request) => request.await,
                None => None,
            };
            rest.await;
            // The docs, lifted into one structure for every server's conventions.
            let doc = reply
                .as_ref()
                .map(|r| hover_docs::from_hover(&r.contents, hover_docs::Source::from_server_id(r.server), language))
                .filter(|d| !d.is_empty());
            let info = reply.as_ref().map(|r| code_lsp::convert::text_of(&r.contents)).filter(|i| !i.trim().is_empty());
            let blocks = info.as_deref().map(|i| hover_markdown(i, language)).unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                if this.hover.sticky {
                    return;
                }
                this.hover.task = None;
                this.hover.pending = None;
                if problems.is_empty() && info.is_none() {
                    if this.hover.visible() {
                        this.hover.hide();
                        cx.notify();
                    }
                    return;
                }
                this.hover.offset = Some(offset);
                this.hover.problems = problems;
                this.hover.info = info;
                this.hover.blocks = blocks;
                this.hover.doc = doc;
                this.hover.scroll = ScrollHandle::new();
                this.hover.closest = None;
                this.hover.grace = None;
                cx.notify();
            });
        }));
    }

    /// F8 / ⇧F8: the cursor to the next (previous) problem, wrapping
    /// around, with the problem shown under it until the cursor moves.
    pub(super) fn next_problem(&mut self, forward: bool, cx: &mut Context<Self>) {
        if !self.language_on() {
            return;
        }
        let mut problems: Vec<_> =
            self.document.read(cx).problems.iter().filter(|p| p.severity != code_lsp::Severity::Hint).cloned().collect();
        if problems.is_empty() {
            cx.emit(super::EditorEvent::Notice("No problems in this file.".into()));
            return;
        }
        problems.sort_by_key(|p| (p.start, p.end));
        let head = self.primary().head;
        let target = if forward {
            problems.iter().find(|p| p.start > head).or(problems.first())
        } else {
            problems.iter().rev().find(|p| p.start < head).or(problems.last())
        };
        let Some(target) = target.cloned() else { return };
        self.set_selections(vec![Selection::cursor(target.start)], true, cx);
        let at: Vec<HoverProblem> = problems
            .iter()
            .filter(|p| p.start <= target.start && target.start <= p.end.max(p.start + 1))
            .map(|p| HoverProblem { severity: p.severity, message: p.message.clone(), source: p.source.clone() })
            .collect();
        self.hover.hide();
        self.hover.offset = Some(target.start);
        self.hover.problems = at;
        self.hover.sticky = true;
        cx.notify();
    }

    // Signature help.

    pub(super) fn open_signature(&mut self, cx: &mut Context<Self>) {
        self.signature.active = true;
        self.schedule_signature(SIGNATURE_DEBOUNCE, cx);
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
                    if this.selections().len() != 1
                        || code_model::open_call(&text, text.len(), language).is_none()
                        || !matches!(status, Status::Ready | Status::Starting)
                    {
                        this.signature.close();
                        cx.notify();
                        return None;
                    }
                    let document = this.document.read(cx);
                    document.lsp_signature_help(head)
                })
                .ok()
                .flatten();
            let Some(request) = request else { return };
            let help = request.await;
            let _ = this.update(cx, |this, cx| {
                match help {
                    Some(help) => {
                        let source = hover_docs::Source::from_server_id(this.document.read(cx).lsp_server().unwrap_or(""));
                        let language = this.language(cx).id;
                        let same = this
                            .signature
                            .help
                            .as_ref()
                            .is_some_and(|old| old.documentation == help.documentation && old.parameter_docs == help.parameter_docs);
                        if !same {
                            let doc = help.documentation.as_ref().map(|text| {
                                let mut doc = markup_doc(text, help.docs_markdown, source, language);
                                // Types from the label (a parameter list, or the whole declaration).
                                hover_docs::fill_parameter_types(
                                    &mut doc,
                                    &hover_docs::CodeBlock { language: language.to_owned(), text: help.label.clone() },
                                );
                                doc
                            });
                            this.signature.doc = doc.filter(|d| !d.is_empty()).map(std::rc::Rc::new);
                            let parameter =
                                help.parameter_docs.as_ref().map(|(text, markdown)| markup_doc(text, *markdown, source, language));
                            this.signature.parameter_doc = parameter.filter(|d| !d.is_empty()).map(std::rc::Rc::new);
                        }
                        this.signature.help = Some(help);
                    }
                    None => this.signature.close(),
                }
                cx.notify();
            });
        }));
    }

    /// For verification runs: the labels in the open list, best first.
    /// A window position inside the open completion list (under its first rows).
    pub fn completion_point_for_test(&self, cx: &App) -> Option<Point<Pixels>> {
        let session = self.completion.session.as_ref()?;
        if let Some(b) = self.completion.drawn.get() {
            return Some(point(b.left() + px(40.), b.top() + px(30.)));
        }
        let metrics = self.metrics?;
        let (x, y) = self.offset_position(session.word_start, cx);
        let origin = self.content_origin();
        Some(point(origin.x + x + px(40.), origin.y + y + metrics.line_height + px(30.)))
    }

    /// The open popups' bounds (completion list, its docs, the parameter
    /// hint) and the primary cursor's line, in window coordinates.
    #[allow(clippy::type_complexity)]
    pub fn popup_bounds_for_test(
        &self,
        cx: &App,
    ) -> (Option<Bounds<Pixels>>, Option<Bounds<Pixels>>, Option<Bounds<Pixels>>, Option<Bounds<Pixels>>) {
        let line = self.metrics.map(|metrics| {
            let (_, y) = self.offset_position(self.primary().head, cx);
            let origin = self.content_origin();
            Bounds::new(point(self.bounds.left(), origin.y + y), size(self.bounds.size.width, metrics.line_height))
        });
        let open = self.completion.visible();
        (
            open.then(|| self.completion.drawn.get()).flatten(),
            open.then(|| self.completion.docs_drawn.get()).flatten(),
            self.signature.help.as_ref().and(self.signature.drawn.get()),
            line,
        )
    }

    pub fn completion_labels_for_test(&self) -> Option<Vec<String>> {
        let session = self.completion.session.as_ref()?;
        Some(session.filtered.iter().map(|&i| session.items[i].label.clone()).collect())
    }

    pub fn hover_for_test(&self) -> Option<(Vec<String>, Option<String>)> {
        self.hover.visible().then(|| (self.hover.problems.iter().map(|p| p.message.clone()).collect(), self.hover.info.clone()))
    }

    /// The hover's structured docs: signature, summary text, section labels.
    pub fn hover_doc_for_test(&self) -> Option<(Option<String>, String, Vec<String>)> {
        let doc = self.hover.doc.as_ref().filter(|_| self.hover.visible())?;
        let summary = super::docs_view::plain_text(&doc.summary);
        Some((doc.signature.as_ref().map(|s| s.text.clone()), summary, doc.sections.iter().map(|s| s.kind.label().to_owned()).collect()))
    }

    /// The selected completion item's docs and the parameter hint's, as present.
    pub fn popup_docs_for_test(&self) -> (bool, bool) {
        let completion = self.completion.session.as_ref().is_some_and(|s| s.doc.as_ref().is_some_and(|(_, d)| d.is_some()));
        (completion, self.signature.doc.is_some() || self.signature.parameter_doc.is_some())
    }

    /// The hover's structured docs, whole.
    pub fn hover_doc_full_for_test(&self) -> Option<hover_docs::Doc> {
        self.hover.doc.clone().filter(|_| self.hover.visible())
    }

    /// The window position over the middle of the character at `offset`.
    pub fn point_for_offset_for_test(&self, offset: usize, cx: &App) -> Option<Point<Pixels>> {
        let metrics = self.metrics?;
        let (x, y) = self.offset_position(offset, cx);
        let origin = self.content_origin();
        Some(point(origin.x + x + metrics.char_width * 0.5, origin.y + y + metrics.line_height * 0.5))
    }

    /// The offset the hover shows, if one shows.
    pub fn hover_offset_for_test(&self) -> Option<usize> {
        self.hover.offset.filter(|_| self.hover.visible())
    }

    pub fn hover_at_for_test(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.schedule_hover(offset, cx);
    }
}
