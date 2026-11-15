//! Typing TeX in notes: `src/math/typing.ts` (`mathTyping`, `mathContext`,
//! `fractionStart`) and the snippet catalog in `src/math/snippets.ts`.
//!
//! Typed characters and a few keys are offered here before Markdown pairing
//! and the list commands, as the Electron editor registers these handlers
//! at the highest precedence.

use crate::change::ChangeSpec;
use crate::selection::EditorSelection;
use crate::snippet::{ActiveSnippet, Snippet, insert_snippet, snippet_template};
use crate::state::{EditorState, Isolate, Transaction};
use markdown::NodeKind;

/// The math settings (`WorkspaceSettings.math*`); all on by default.
#[derive(Clone, Debug, PartialEq)]
pub struct MathSettings {
    pub snippets: bool,
    pub auto_expand: bool,
    pub pairs: bool,
    pub auto_fraction: bool,
    pub auto_subscript: bool,
    pub matrix_shortcuts: bool,
    pub tab_out: bool,
    pub selection_shortcuts: bool,
    /// Built-ins with custom entries applied, enabled ones only, longest
    /// trigger first (`mathSnippets(settings.mathCustomSnippets)`).
    pub entries: Vec<MathSnippet>,
}

impl Default for MathSettings {
    fn default() -> Self {
        MathSettings {
            snippets: true,
            auto_expand: true,
            pairs: true,
            auto_fraction: true,
            auto_subscript: true,
            matrix_shortcuts: true,
            tab_out: true,
            selection_shortcuts: true,
            entries: math_snippets(&[]),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnippetMode {
    Math,
    Text,
    Display,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MathSnippet {
    pub trigger: String,
    pub replacement: String,
    pub description: String,
    pub mode: SnippetMode,
    pub auto: bool,
    pub enabled: bool,
}

fn math(trigger: &str, replacement: &str, description: &str, auto: bool) -> MathSnippet {
    MathSnippet {
        trigger: trigger.into(),
        replacement: replacement.into(),
        description: description.into(),
        mode: SnippetMode::Math,
        auto,
        enabled: true,
    }
}

/// `defaultMathSnippets`, in order.
pub fn default_math_snippets() -> Vec<MathSnippet> {
    let mut list = vec![
        MathSnippet { mode: SnippetMode::Text, ..math("mk", "$$0$", "Inline equation", true) },
        MathSnippet { mode: SnippetMode::Text, ..math("dm", "\n$$\n$0\n$$", "Display equation", true) },
    ];
    let greek = [
        ("a", "alpha"),
        ("b", "beta"),
        ("g", "gamma"),
        ("G", "Gamma"),
        ("d", "delta"),
        ("D", "Delta"),
        ("e", "epsilon"),
        ("z", "zeta"),
        ("t", "theta"),
        ("T", "Theta"),
        ("i", "iota"),
        ("k", "kappa"),
        ("l", "lambda"),
        ("s", "sigma"),
        ("S", "Sigma"),
        ("u", "upsilon"),
        ("o", "omega"),
        ("O", "Omega"),
        ("p", "pi"),
        ("f", "phi"),
        ("m", "mu"),
        ("n", "nu"),
        ("r", "rho"),
    ];
    list.extend(greek.iter().map(|(key, name)| math(&format!("@{key}"), &format!("\\{name} "), name, true)));
    list.extend([
        math(":e", "\\varepsilon ", "Variant epsilon", true),
        math(":t", "\\vartheta ", "Variant theta", true),
        math("//", "\\frac{$0}{$1}$2", "Fraction", true),
        math("sq", "\\sqrt{$0}$1", "Square root", true),
        math("sr", "^{2}", "Square", true),
        math("cb", "^{3}", "Cube", true),
        math("rd", "^{$0}$1", "Power", true),
        math("_", "_{$0}$1", "Subscript", true),
        math("^", "^{$0}$1", "Superscript", true),
        math("invs", "^{-1}", "Inverse", true),
        math("ee", "e^{$0}$1", "Exponential", true),
        math("text", "\\text{$0}$1", "Text in math", true),
        math("bf", "\\mathbf{$0}$1", "Bold math", true),
        math("rm", "\\mathrm{$0}$1", "Upright math", true),
        math("vec", "\\vec{$0}$1", "Vector", true),
        math("hat", "\\hat{$0}$1", "Hat accent", true),
        math("bar", "\\bar{$0}$1", "Bar accent", true),
        math("dot", "\\dot{$0}$1", "Time derivative", true),
        math("ddot", "\\ddot{$0}$1", "Second derivative", false),
        math("sum", "\\sum_{$0}^{$1}$2", "Sum", true),
        math("prod", "\\prod_{$0}^{$1}$2", "Product", true),
        math("lim", "\\lim_{$0 \\to $1}$2", "Limit", true),
        math("int", "\\int $0\\,d$1$2", "Integral", false),
        math("dint", "\\int_{$0}^{$1} $2\\,d$3$4", "Definite integral", true),
        math("par", "\\frac{\\partial $0}{\\partial $1}$2", "Partial derivative", false),
        math("ddt", "\\frac{d}{dt}", "Time derivative operator", true),
    ]);
    let symbols = [
        ("ooo", "infty"),
        ("xx", "times"),
        ("**", "cdot"),
        ("+-", "pm"),
        ("-+", "mp"),
        ("!=", "neq"),
        (">=", "geq"),
        ("<=", "leq"),
        ("===", "equiv"),
        ("->", "to"),
        ("=>", "implies"),
        ("!>", "mapsto"),
        ("...", "dots"),
        ("del", "nabla"),
        ("inn", "in"),
        ("sub=", "subseteq"),
        ("sup=", "supseteq"),
    ];
    list.extend(symbols.iter().map(|(key, name)| math(key, &format!("\\{name} "), name, true)));
    for name in ["sin", "cos", "tan", "log", "ln", "exp", "det", "arcsin", "arccos", "arctan"] {
        list.push(math(name, &format!("\\{name} "), name, false));
    }
    for (key, name) in [("RR", "R"), ("NN", "N"), ("ZZ", "Z"), ("CC", "C")] {
        list.push(math(key, &format!("\\mathbb{{{name}}}"), &format!("Number set {name}"), true));
    }
    for (key, env) in [("pmat", "pmatrix"), ("bmat", "bmatrix"), ("matrix", "matrix"), ("cases", "cases"), ("align", "aligned")] {
        list.push(math(key, &format!("\\begin{{{env}}}\n$0\n\\end{{{env}}}"), &format!("{env} environment"), true));
    }
    list.extend([
        math("lr(", "\\left($0\\right)$1", "Growing parentheses", true),
        math("lr[", "\\left[$0\\right]$1", "Growing brackets", true),
        math("box", "\\boxed{$0}$1", "Box an expression", false),
        math("cancel", "\\cancel{$0}$1", "Cancel an expression", false),
        math("bra", "\\bra{$0}$1", "Bra", true),
        math("ket", "\\ket{$0}$1", "Ket", true),
        math("cee", "\\ce{$0}$1", "Chemical equation", true),
        math("pu", "\\pu{$0}$1", "Physical units", true),
    ]);
    list
}

/// `mathSnippets`: custom entries override built-ins by trigger; enabled
/// ones only, longest trigger first (stable for equal lengths).
pub fn math_snippets(custom: &[MathSnippet]) -> Vec<MathSnippet> {
    let mut entries = default_math_snippets();
    for item in custom {
        match entries.iter_mut().find(|e| e.trigger == item.trigger) {
            Some(existing) => *existing = item.clone(),
            None => entries.push(item.clone()),
        }
    }
    let mut entries: Vec<MathSnippet> = entries.into_iter().filter(|e| e.enabled).collect();
    entries.sort_by(|a, b| b.trigger.encode_utf16().count().cmp(&a.trigger.encode_utf16().count()));
    entries
}

/// Where math is open at `at` (`mathContext`): the source start, display
/// math (`$$`), and whether the caret is inside `\text{…}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MathContext {
    pub from: usize,
    pub display: bool,
    pub text: bool,
}

/// Unclosed frontmatter at the start: nothing there is math.
fn in_open_frontmatter(state: &EditorState, at: usize) -> bool {
    let text = state.text();
    if !text.starts_with("---\n") {
        return false;
    }
    let head = &text[..floor(text, at.min(100_000))];
    let rest = &head[4.min(head.len())..];
    !(rest.contains("\n---\n") || rest.ends_with("\n---"))
}

fn floor(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

pub fn math_context(state: &EditorState, at: usize) -> Option<MathContext> {
    if in_open_frontmatter(state, at) {
        return None;
    }
    let text = state.text();
    let tree = state.tree();
    let mut node = Some(tree.resolve_inner(at as u32, -1));
    while let Some(n) = node {
        match n.kind() {
            NodeKind::FencedCode
            | NodeKind::CodeBlock
            | NodeKind::InlineCode
            | NodeKind::HTMLBlock
            | NodeKind::HTMLTag
            | NodeKind::Link
            | NodeKind::Image
            | NodeKind::Autolink => return None,
            NodeKind::InlineMath | NodeKind::MathBlock => {
                let (from, to) = (n.from() as usize, n.to() as usize);
                let size = if text[from..].starts_with("$$") && !(to == from + 2 && at == from + 1) { 2 } else { 1 };
                if at < from + size || n.kind() == NodeKind::InlineMath && at > to.saturating_sub(size) {
                    return None;
                }
                let start = from + size;
                return Some(MathContext { from: start, display: size == 2, text: inside_math_text(&text[start..at.max(start)]) });
            }
            _ => {}
        }
        node = n.parent();
    }
    // An unclosed `$` on the line: scan `` `code` ``, `\x` escapes and `$` runs.
    let line = state.line_at(at);
    let before = &text[line.from..at];
    let mut opening: Option<(usize, bool)> = None;
    let bytes = before.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'`' => {
                let run = bytes[i..].iter().take_while(|b| **b == b'`').count();
                let rest = &before[i + run..];
                match rest.find('`') {
                    Some(close) => {
                        let closing = rest[close..].bytes().take_while(|b| *b == b'`').count();
                        i += run + close + closing;
                    }
                    None => i += run,
                }
            }
            b'\\' => i += 1 + before[i + 1..].chars().next().map_or(0, char::len_utf8),
            b'$' => {
                let run = if bytes.get(i + 1) == Some(&b'$') { 2 } else { 1 };
                match opening {
                    Some((_, display)) if display == (run == 2) => opening = None,
                    None => opening = Some((line.from + i + run, run == 2)),
                    _ => {}
                }
                i += run;
            }
            _ => i += 1,
        }
    }
    opening.map(|(from, display)| MathContext { from, display, text: inside_math_text(&text[from..at.max(from)]) })
}

/// Inside `\text{…}` (and friends), where TeX typing aids stay off.
fn inside_math_text(text: &str) -> bool {
    let mut stack: Vec<bool> = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                let name: String = text[i + 1..].chars().take_while(|c| c.is_ascii_alphabetic()).collect();
                if ["text", "textrm", "textsf", "textbf", "operatorname"].contains(&name.as_str()) {
                    let after = &text[i + 1 + name.len()..];
                    let spaces = after.len() - after.trim_start().len();
                    if after.trim_start().starts_with('{') {
                        stack.push(true);
                        i += 1 + name.len() + spaces + 1;
                        continue;
                    }
                }
                i += 1 + text[i + 1..].chars().next().map_or(0, char::len_utf8);
            }
            b'{' => {
                stack.push(stack.last() == Some(&true));
                i += 1;
            }
            b'}' => {
                stack.pop();
                i += 1;
            }
            _ => i += 1,
        }
    }
    stack.last() == Some(&true)
}

fn can_start_math(state: &EditorState, at: usize) -> bool {
    let mut node = Some(state.tree().resolve_inner(at as u32, -1));
    while let Some(n) = node {
        if matches!(
            n.kind(),
            NodeKind::InlineCode | NodeKind::FencedCode | NodeKind::CodeBlock | NodeKind::HTMLBlock | NodeKind::Link | NodeKind::Image
        ) {
            return false;
        }
        node = n.parent();
    }
    !in_open_frontmatter(state, at)
}

/// `fractionStart`: where the atom left of `/` starts, keeping brackets
/// balanced and command names whole.
pub fn fraction_start(text: &str) -> Option<usize> {
    let close = text.chars().last()?;
    if let Some(open) = match close {
        ')' => Some('('),
        '}' => Some('{'),
        ']' => Some('['),
        _ => None,
    } {
        let mut depth = 0;
        for (i, ch) in text.char_indices().rev() {
            if ch == close {
                depth += 1;
            }
            if ch == open {
                depth -= 1;
                if depth == 0 {
                    if i > 0 && matches!(text.as_bytes()[i - 1], b'_' | b'^') {
                        return fraction_start(&text[..i - 1]);
                    }
                    return Some(command_start(&text[..i]).unwrap_or(i));
                }
            }
        }
        return None;
    }
    if let Some(start) = command_start(text) {
        return Some(start);
    }
    // `[\p{L}\p{N}.]+$`
    let start = text.char_indices().rev().take_while(|(_, c)| c.is_alphanumeric() || *c == '.').last().map(|(i, _)| i)?;
    Some(start)
}

/// `\\[A-Za-z]+$`: where a trailing command name starts.
fn command_start(text: &str) -> Option<usize> {
    let letters = text.bytes().rev().take_while(|b| b.is_ascii_alphabetic()).count();
    (letters > 0 && text.len() > letters && text.as_bytes()[text.len() - letters - 1] == b'\\').then(|| text.len() - letters - 1)
}

fn in_matrix(text: &str) -> bool {
    let envs = ["pmatrix", "bmatrix", "Bmatrix", "vmatrix", "Vmatrix", "matrix", "cases", "aligned", "align", "array"];
    let mut last: Option<(usize, &str)> = None;
    let mut search = 0;
    while let Some(i) = text[search..].find("\\begin{").map(|i| search + i) {
        let rest = &text[i + 7..];
        if let Some(env) = envs.iter().find(|env| rest.starts_with(&format!("{env}}}"))) {
            last = Some((i + 7 + env.len() + 1, env));
        }
        search = i + 7;
    }
    last.is_some_and(|(end, env)| !text[end..].contains(&format!("\\end{{{env}}}")))
}

/// What the math layer did with input.
pub struct MathEdit {
    pub tr: Transaction,
    /// The snippet to keep active (`None` leaves the current one to map).
    pub snippet: Option<Option<ActiveSnippet>>,
}

impl MathEdit {
    fn plain(tr: Transaction) -> Self {
        MathEdit { tr, snippet: None }
    }
}

fn insert_at(state: &EditorState, from: usize, to: usize, value: &str, anchor: usize) -> MathEdit {
    MathEdit::plain(
        state
            .update([ChangeSpec::replace(from, to, value)])
            .with_selection(EditorSelection::single(anchor, anchor))
            .user_event("input.type")
            .isolate(Isolate::Before),
    )
}

fn snippet_edit(state: &EditorState, replacement: &str, from: usize, to: usize) -> MathEdit {
    let (tr, active) = insert_snippet(state, &Snippet::parse(&snippet_template(replacement)), from, to);
    MathEdit { tr, snippet: Some(active) }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric()
}

/// `expand`: a snippet whose trigger ends at the caret once `typed` is in
/// (Tab passes `manual` and nothing typed).
fn expand(state: &EditorState, settings: &MathSettings, from: usize, to: usize, typed: &str, manual: bool) -> Option<MathEdit> {
    if !settings.snippets || !manual && !settings.auto_expand {
        return None;
    }
    let context = math_context(state, from);
    if context.is_some_and(|c| c.text) || context.is_none() && !can_start_math(state, from) {
        return None;
    }
    let text = state.text();
    // 80 UTF-16 units back, as `sliceDoc(from - 80, from)`.
    let mut start_back = from;
    let mut units = 0;
    for (i, ch) in text[..from].char_indices().rev() {
        units += ch.len_utf16();
        if units > 80 {
            break;
        }
        start_back = i;
    }
    let before = format!("{}{typed}", &text[start_back..from]);
    let last = typed.chars().last();
    for entry in &settings.entries {
        if !manual && (!entry.auto || entry.trigger.chars().last() != last) {
            continue;
        }
        if !before.ends_with(&entry.trigger) {
            continue;
        }
        let mode_ok = match entry.mode {
            SnippetMode::Text => context.is_none(),
            SnippetMode::Math => context.is_some(),
            SnippetMode::Display => context.is_some_and(|c| c.display),
        };
        if !mode_ok {
            continue;
        }
        let start = from + typed.len() - entry.trigger.len();
        let prefix = &before[..before.len() - entry.trigger.len()];
        let word_before = prefix.chars().last().is_some_and(|c| is_word(c) || c == '_' || c == '\\');
        if entry.mode == SnippetMode::Text && word_before || command_tail(prefix) {
            continue;
        }
        let mut replacement = entry.replacement.clone();
        if entry.mode == SnippetMode::Text && replacement.contains('\n') {
            let line = state.line_at(start);
            let marker = list_marker_width(state.line_text(line));
            if marker > 0 {
                replacement = replacement.replace('\n', &format!("\n{}", " ".repeat(marker)));
            }
        }
        return Some(snippet_edit(state, &replacement, start, to));
    }
    None
}

/// `/\\[A-Za-z]*$/`: never expand inside a command name.
fn command_tail(prefix: &str) -> bool {
    let letters = prefix.bytes().rev().take_while(|b| b.is_ascii_alphabetic()).count();
    prefix.len() > letters && prefix.as_bytes()[prefix.len() - letters - 1] == b'\\'
}

/// `/^\s*(?:[-+*]|\d+[.)])\s+/`'s match, trimmed at the start: its length.
fn list_marker_width(line: &str) -> usize {
    let rest = line.trim_start();
    let marker = if rest.starts_with(['-', '+', '*']) {
        1
    } else {
        let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digits > 0 && matches!(rest.as_bytes().get(digits), Some(b'.' | b')')) { digits + 1 } else { return 0 }
    };
    let spaces = rest[marker..].bytes().take_while(|b| b.is_ascii_whitespace()).count();
    if spaces == 0 { 0 } else { marker + spaces }
}

/// The input handler: one typed character over the main selection.
pub fn input(state: &EditorState, settings: &MathSettings, text: &str) -> Option<MathEdit> {
    if state.read_only() || text.encode_utf16().count() != 1 || state.selection().ranges().len() != 1 {
        return None;
    }
    let ch = text.chars().next()?;
    let main = state.selection().main();
    let (from, to) = (main.from, main.to);
    let doc = state.text();
    let context = math_context(state, from);
    if from == to
        && let Some(edit) = expand(state, settings, from, to, text, false)
    {
        return Some(edit);
    }
    if context.is_some_and(|c| c.text) {
        return None;
    }
    if settings.selection_shortcuts
        && from < to
        && let Some(context) = context
        && math_context(state, to).map(|c| c.from) == Some(context.from)
    {
        let command = match ch {
            'S' => Some("\\sqrt"),
            'C' => Some("\\cancel"),
            'U' => Some("\\underbrace"),
            'O' => Some("\\overbrace"),
            'B' => Some("\\boxed"),
            _ => None,
        };
        if let Some(command) = command {
            let tail = match ch {
                'U' => "_{$0}$1",
                'O' => "^{$0}$1",
                _ => "$0",
            };
            return Some(snippet_edit(state, &format!("{command}{{{}}}{tail}", &doc[from..to]), from, to));
        }
    }
    let next = &doc[to..];
    let prev_char = doc[..from].chars().last();
    if settings.pairs && ch == '$' && can_start_math(state, from) {
        if from == to && next.starts_with('$') {
            if doc[..from].ends_with('$') && !doc[..from.saturating_sub(1)].ends_with('$') {
                return Some(insert_at(state, from, from, "$$", from + 1));
            }
            return Some(MathEdit::plain(state.select(EditorSelection::single(from + 1, from + 1))));
        }
        if context.is_none() && !prev_char.is_some_and(|c| c.is_alphanumeric() || c == '\\') {
            return Some(insert_at(state, from, to, &format!("${}$", &doc[from..to]), from + 1));
        }
    }
    let context = context?;
    if settings.pairs && matches!(ch, '(' | '[' | '{') {
        let close = match ch {
            '(' => ')',
            '[' => ']',
            _ => '}',
        };
        return Some(insert_at(state, from, to, &format!("{ch}{}{close}", &doc[from..to]), from + 1));
    }
    if settings.pairs && matches!(ch, ')' | ']' | '}') && from == to && next.starts_with(ch) {
        return Some(MathEdit::plain(state.select(EditorSelection::single(from + 1, from + 1))));
    }
    if settings.auto_subscript && from == to && ch.is_ascii_digit() {
        // `(?<![\\\p{L}])([A-Za-z])$`
        let before = &doc[context.from..from];
        let mut chars = before.chars().rev();
        if let Some(letter) = chars.next()
            && letter.is_ascii_alphabetic()
            && !chars.next().is_some_and(|c| c == '\\' || c.is_alphabetic())
        {
            return Some(insert_at(state, from, from, &format!("_{{{ch}}}"), from + 4));
        }
    }
    if settings.auto_fraction && ch == '/' && from == to {
        let before = &doc[context.from..from];
        if let Some(start) = fraction_start(before) {
            return Some(snippet_edit(state, &format!("\\frac{{{}}}{{$0}}$1", &before[start..]), context.from + start, to));
        }
    }
    // Keep Markdown's emphasis pairing from rewriting TeX characters.
    if matches!(ch, '*' | '_' | '~' | '`') {
        return Some(insert_at(state, from, to, text, from + text.len()));
    }
    None
}

/// The keys the math layer takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathKey {
    Tab,
    Backspace,
    Enter,
    /// Shift-Enter: a matrix row.
    Row,
}

/// `command(kind)`, after the snippet's own Tab handling.
pub fn key(state: &EditorState, settings: &MathSettings, key: MathKey) -> Option<MathEdit> {
    if state.read_only() {
        return None;
    }
    let main = state.selection().main();
    let (from, to, empty) = (main.from, main.to, main.is_empty());
    let doc = state.text();
    let context = math_context(state, from);
    match key {
        MathKey::Tab => {
            if empty && let Some(edit) = expand(state, settings, from, to, "", true) {
                return Some(edit);
            }
            let context = context.filter(|c| !c.text)?;
            if settings.tab_out && doc[from..].starts_with([')', '}', ']', '$']) {
                let mut end = from + 1;
                if doc[from..].starts_with("$$") {
                    end += 1;
                }
                return Some(MathEdit::plain(state.select(EditorSelection::single(end, end))));
            }
            if settings.matrix_shortcuts && in_matrix(&doc[context.from..from]) {
                return Some(MathEdit::plain(
                    state
                        .update([ChangeSpec::replace(from, to, " & ")])
                        .with_selection(EditorSelection::single(from + 3, from + 3))
                        .user_event("input.type"),
                ));
            }
            None
        }
        MathKey::Backspace => {
            let pair = from > 0 && doc.is_char_boundary(from - 1) && doc.len() > from;
            let around = if pair { &doc[from - 1..floor(doc, from + 1)] } else { "" };
            if settings.pairs && empty && ["$$", "()", "[]", "{}"].contains(&around) && (context.is_some() || around == "$$") {
                return Some(MathEdit::plain(
                    state
                        .update([ChangeSpec::replace(from - 1, from + 1, "")])
                        .with_selection(EditorSelection::single(from - 1, from - 1))
                        .user_event("delete.backward"),
                ));
            }
            None
        }
        MathKey::Enter | MathKey::Row => {
            let context = context.filter(|c| !c.text)?;
            let matrix = settings.matrix_shortcuts && in_matrix(&doc[context.from..from]);
            let line = state.line_at(from);
            let indent: String = state.line_text(line).chars().take_while(|c| c.is_whitespace()).collect();
            let insert = format!("{}\n{indent}", if matrix { " \\\\" } else { "" });
            let anchor = from + insert.len();
            Some(MathEdit::plain(
                state
                    .update([ChangeSpec::replace(from, to, insert)])
                    .with_selection(EditorSelection::single(anchor, anchor))
                    .user_event("input.type")
                    .scroll(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Config;

    fn state(text: &str) -> EditorState {
        let caret = text.find('|').unwrap();
        let doc = text.replace('|', "");
        EditorState::new(&doc, Config::default()).with_selection(EditorSelection::single(caret, caret))
    }

    fn typed(text: &str, input_text: &str) -> String {
        let mut s = state(text);
        let edit = input(&s, &MathSettings::default(), input_text).expect("handled");
        s.apply(edit.tr);
        let caret = s.selection().main().head();
        format!("{}|{}", &s.text()[..caret], &s.text()[caret..])
    }

    #[test]
    fn contexts() {
        let s = state("a $x| b");
        assert_eq!(math_context(&s, s.selection().main().head()).map(|c| (c.from, c.display)), Some((3, false)));
        let s = state("`$x|`");
        assert_eq!(math_context(&s, s.selection().main().head()), None);
        let s = state("$\\text{ab|}$");
        assert!(math_context(&s, s.selection().main().head()).unwrap().text);
    }

    #[test]
    fn pairs_and_auto_aids() {
        assert_eq!(typed("a |", "$"), "a $|$");
        assert_eq!(typed("$x|$", "$"), "$x$|");
        assert_eq!(typed("$|$", "("), "$(|)$");
        assert_eq!(typed("$(x|)$", ")"), "$(x)|$");
        assert_eq!(typed("$x|$", "2"), "$x_{2}|$");
        let s = state("$\\pi|$");
        assert!(input(&s, &MathSettings::default(), "2").is_none());
    }

    #[test]
    fn fractions() {
        assert_eq!(fraction_start("x+ab"), Some(2));
        assert_eq!(fraction_start("(a+b)"), Some(0));
        assert_eq!(fraction_start("\\sin(x)"), Some(0));
        assert_eq!(fraction_start("x^{2}"), Some(0));
        assert_eq!(typed("$a|$", "/"), "$\\frac{a}{|}$");
    }

    #[test]
    fn snippets_expand() {
        assert_eq!(typed("$@|$", "a"), "$\\alpha |$");
        assert_eq!(typed("$s|$", "q"), "$\\sqrt{|}$");
        assert_eq!(typed("see m|", "k"), "see $|$");
    }

    #[test]
    fn keys() {
        let s = state("$(x|)$");
        let edit = key(&s, &MathSettings::default(), MathKey::Tab).unwrap();
        let mut s2 = s.clone();
        s2.apply(edit.tr);
        assert_eq!(s2.selection().main().head(), 4);
        let s = state("$$\n\\begin{pmatrix}\na|\n");
        let edit = key(&s, &MathSettings::default(), MathKey::Enter).unwrap();
        let mut s2 = s.clone();
        s2.apply(edit.tr);
        assert!(s2.text().contains("a \\\\\n"));
    }
}

/// `src/math/completion.ts`'s commands: label (with its backslash) and
/// CodeMirror snippet template.
pub fn completion_commands() -> Vec<(String, String)> {
    let mut list: Vec<(String, String)> = [
        ("frac", "\\frac{${1}}{${2}}${0}"),
        ("sqrt", "\\sqrt{${1}}${0}"),
        ("sum", "\\sum_{${1}}^{${2}}${0}"),
        ("int", "\\int_{${1}}^{${2}}${0}"),
        ("text", "\\text{${1}}${0}"),
        ("vec", "\\vec{${1}}${0}"),
        ("boxed", "\\boxed{${1}}${0}"),
        ("ce", "\\ce{${1}}${0}"),
    ]
    .iter()
    .map(|(name, template)| (format!("\\{name}"), (*template).to_owned()))
    .collect();
    let names = "alpha beta gamma delta epsilon theta lambda mu nu pi rho sigma tau phi psi omega Gamma Delta Theta Lambda Sigma Phi Psi Omega infty partial nabla cdot times pm neq leq geq equiv approx to implies sin cos tan log ln exp";
    list.extend(names.split(' ').map(|name| (format!("\\{name}"), format!("\\{name} "))));
    list
}

/// The open completion: where the typed command starts and the matching
/// options, best first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MathCompletion {
    pub from: usize,
    pub to: usize,
    pub options: Vec<(String, String)>,
}

/// `complete`: in math (not `\text{…}`), a `\name` before the caret offers
/// the commands. Ranking approximates CodeMirror's fuzzy matcher: exact
/// prefix, then case-insensitive prefix, substring, then in-order letters.
pub fn math_completion(state: &EditorState, at: usize) -> Option<MathCompletion> {
    let context = math_context(state, at)?;
    if context.text {
        return None;
    }
    let text = state.text();
    let letters = text[..at].bytes().rev().take_while(|b| b.is_ascii_alphabetic()).count();
    let from = at.checked_sub(letters + 1)?;
    if from < context.from || text.as_bytes()[from] != b'\\' {
        return None;
    }
    let typed = &text[from..at];
    let lower = typed.to_lowercase();
    let subsequence = |label: &str| {
        let mut chars = label.chars();
        lower.chars().all(|c| chars.any(|l| l.to_ascii_lowercase() == c))
    };
    let mut ranked: Vec<(u8, (String, String))> = completion_commands()
        .into_iter()
        .filter_map(|(label, template)| {
            let rank = if label.starts_with(typed) {
                0
            } else if label.to_lowercase().starts_with(&lower) {
                1
            } else if label.to_lowercase().contains(&lower[1..]) {
                2
            } else if subsequence(&label) {
                3
            } else {
                return None;
            };
            Some((rank, (label, template)))
        })
        .collect();
    ranked.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.0.cmp(&b.1.0)));
    let options: Vec<(String, String)> = ranked.into_iter().map(|(_, option)| option).collect();
    (!options.is_empty()).then_some(MathCompletion { from, to: at, options })
}

/// Accepting an option: its snippet over the typed command.
pub fn accept_completion(state: &EditorState, completion: &MathCompletion, index: usize) -> Option<MathEdit> {
    let (_, template) = completion.options.get(index)?;
    let (tr, active) = insert_snippet(state, &Snippet::parse(template), completion.from, completion.to);
    Some(MathEdit { tr: tr.user_event("input.complete"), snippet: Some(active) })
}

#[cfg(test)]
mod completion_tests {
    use super::*;
    use crate::state::Config;

    #[test]
    fn completes_commands_in_math() {
        let state = EditorState::new("$\\fr$", Config::default()).with_selection(EditorSelection::single(4, 4));
        let completion = math_completion(&state, 4).unwrap();
        assert_eq!(completion.from, 1);
        assert_eq!(completion.options[0].0, "\\frac");
        let edit = accept_completion(&state, &completion, 0).unwrap();
        let mut state = state;
        state.apply(edit.tr);
        assert_eq!(state.text(), "$\\frac{}{}$");
        // `${1}` first; `${0}` is the final stop.
        assert_eq!(state.selection().main().head(), 7);
        assert!(math_completion(&EditorState::new("\\fr", Config::default()), 3).is_none());
    }
}
