//! The Vim layer's table: the registry's Vim keys (`.vim(..)`,
//! `.vim_in(..)` and `keymap.json`'s `"mode": "vim"` sections) as
//! sequences of [`Token`]s, and [`Table::lookup`], which answers "what do
//! these keys do here?" for a focused element's context stack.
//!
//! Pure: no gpui window. The runtime (`super`) feeds it keystrokes; the
//! which-key popup lists [`Lookup::next`]; the tests drive it with context
//! stacks written by hand.

use crate::keymap::Planned;
use editor_core::vim::{Key, KeyCode};
use gpui_kit::{KeyBindingContextPredicate, KeyContext, Keystroke};
use std::collections::HashMap;
use std::rc::Rc;

/// One key in Vim's sense: the character typed (`g`, `T`, `|`, `:`), a
/// ⌃ chord (`ctrl-w`), or a named key (`space`, `escape`, `shift-left`).
/// Registry strings (`shift-t`, `ctrl-w`) and live keystrokes come to the
/// same token, whatever the keyboard layout did with Shift.
pub type Token = String;

/// The leader as the registry writes it.
pub const LEADER: &str = "space";
/// The second leader, which works where Space pans, plays or focuses
/// (canvases and media; docs/research/keymaps.md §4.2).
pub const LOCAL_LEADER: &str = "\\";

/// A synthetic context the layer adds to the stack when the focused view
/// reads its own single letters (a canvas, Feeds, Learn): bindings for
/// plain keys say `!VimOwnKeys`, so only `\`, ⌃W, ⌃hjkl and `:` reach
/// those views (§4.3).
pub const OWN_KEYS: &str = "VimOwnKeys";

/// Views that read single letters themselves (§5.10, §5.11): the Artboard's
/// PureRef keys, Drawing's tool letters, the Library's Eagle keys, Feeds'
/// Google Reader keys, Learn's answer keys, the lightbox, and the ribbon's
/// control centre's letters (`ribbon::control`).
/// Canvases where Space is the leader only when tapped: holding it and
/// dragging pans, so the key goes to the canvas, which opens the leader on
/// a quick release with no drag (`vim_layer::leader`).
pub const TAP_LEADER_VIEWS: &[&str] = &["Artboard", "DrawingCanvas"];

/// Whether Space goes to the canvas first (a tap-leader view has focus).
pub fn taps_for_leader(contexts: &[KeyContext]) -> bool {
    contexts.iter().any(|c| TAP_LEADER_VIEWS.iter().any(|v| c.contains(v)))
}

pub const OWN_KEY_VIEWS: &[&str] =
    &["Artboard", "DrawingCanvas", "Library", "LibraryViewer", "FeedsPane", "LearnPane", "Lightbox", "ControlCentre"];

/// Contexts whose focus takes typed text: every gpui-component field
/// (`ui::TextInput` and the palette's, Settings' and dialogs' fields), the
/// terminal (always insert, §5.8; terminal-normal hands its keys to the
/// layer itself), and any view that marks itself with [`TEXT_MARKER`]: a
/// page whose field has focus or that is in passthrough, a canvas's text.
pub const TEXT_VIEWS: &[&str] = &["Input", "TerminalPane", TEXT_MARKER];

/// Views that are navigation normal wherever they are embedded: a chat's
/// timeline inside Learn (an own-keys view) gets the Chat applet's keys,
/// exactly (docs/keymaps.md → Chat).
pub const NORMAL_VIEWS: &[&str] = &["ChatPane"];

/// What a view adds to its key context while it takes typed text of its
/// own (a canvas's text being edited, a page's field or passthrough):
/// `.key_context("DrawingCanvas VimText")`.
pub const TEXT_MARKER: &str = "VimText";

/// Contexts of the editors that run the Vim engine; they carry
/// `vim_mode` (`insert`, `normal`, …) while Vim mode is on.
pub const EDITORS: &[&str] = &["NotolibraEditor", "CodeEditor"];

/// What the focused element does with a plain key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    /// It takes text (insert mode, a field, the terminal, a page): only ⌘
    /// keys and Escape reach the app.
    Text,
    /// Navigation normal: every Vim key.
    Normal,
    /// A view that reads its own letters: `\` leader, ⌃W, ⌃hjkl and `:`.
    OwnKeys,
}

/// How the focused element takes keys, from its context stack (outermost
/// first). The deepest context that decides wins: a field inside Files is
/// text; Files itself is normal; a note editor follows its `vim_mode`.
pub fn classify(contexts: &[KeyContext]) -> Focus {
    for context in contexts.iter().rev() {
        if TEXT_VIEWS.iter().any(|t| context.contains(t)) {
            return Focus::Text;
        }
        if EDITORS.iter().any(|e| context.contains(e)) {
            return match context.get("vim_mode").map(|m| m.as_ref()) {
                Some("insert" | "replace") | None => Focus::Text,
                // normal, visual, operator, and `read` (Reading view).
                Some(_) => Focus::Normal,
            };
        }
        if NORMAL_VIEWS.iter().any(|v| context.contains(v)) {
            return Focus::Normal;
        }
        if OWN_KEY_VIEWS.iter().any(|v| context.contains(v)) {
            return Focus::OwnKeys;
        }
    }
    Focus::Normal
}

// ---- tokens --------------------------------------------------------------

/// What a shifted punctuation key types on a US layout, for registry
/// strings written `shift-[` (the symbol itself, `{`, is the usual form).
fn shifted(c: char) -> char {
    match c {
        '[' => '{',
        ']' => '}',
        '\\' => '|',
        ';' => ':',
        '\'' => '"',
        ',' => '<',
        '.' => '>',
        '/' => '?',
        '`' => '~',
        '-' => '_',
        '=' => '+',
        '1' => '!',
        '2' => '@',
        '3' => '#',
        '4' => '$',
        '5' => '%',
        '6' => '^',
        '7' => '&',
        '8' => '*',
        '9' => '(',
        '0' => ')',
        c => c.to_ascii_uppercase(),
    }
}

/// One registry keystroke (`shift-t`, `ctrl-w`, `space`, `|`) as a token.
pub fn token_of_stroke(stroke: &str) -> Token {
    let mut mods = Vec::new();
    let mut rest = stroke;
    while let Some(at) = rest.find('-') {
        if at == 0 || at + 1 == rest.len() {
            break;
        }
        mods.push(&rest[..at]);
        rest = &rest[at + 1..];
    }
    let has = |m: &str| mods.contains(&m);
    let mut chars = rest.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if has("ctrl") || has("alt") || has("cmd") {
            let mut out = String::new();
            for m in ["ctrl", "alt", "cmd"] {
                if has(m) {
                    out.push_str(m);
                    out.push('-');
                }
            }
            out.push(c.to_ascii_lowercase());
            return out;
        }
        return if has("shift") { shifted(c).to_string() } else { c.to_string() };
    }
    let mut out = String::new();
    for m in ["ctrl", "alt", "shift", "cmd"] {
        if has(m) {
            out.push_str(m);
            out.push('-');
        }
    }
    out.push_str(rest);
    out
}

/// A registry key string (`ctrl-w h`, `space w shift-v`) as tokens.
pub fn tokens_of(keys: &str) -> Vec<Token> {
    keys.split_whitespace().map(token_of_stroke).collect()
}

/// The engine's key as a token: what the editors pass on (`gt`, ⌃W, a
/// count and Space).
pub fn token_of_key(key: &Key) -> Option<Token> {
    if key.cmd || key.alt {
        return None;
    }
    let named = |name: &str| -> Token {
        let mut out = String::new();
        if key.ctrl {
            out.push_str("ctrl-");
        }
        if key.shift {
            out.push_str("shift-");
        }
        out.push_str(name);
        out
    };
    Some(match key.code {
        KeyCode::Char(' ') => named("space"),
        KeyCode::Char(c) if key.ctrl => format!("ctrl-{}", c.to_ascii_lowercase()),
        KeyCode::Char(c) => c.to_string(),
        KeyCode::Escape => named("escape"),
        KeyCode::Enter => named("enter"),
        KeyCode::Backspace => named("backspace"),
        KeyCode::Delete => named("delete"),
        KeyCode::Tab => named("tab"),
        KeyCode::Left => named("left"),
        KeyCode::Right => named("right"),
        KeyCode::Up => named("up"),
        KeyCode::Down => named("down"),
        KeyCode::Home => named("home"),
        KeyCode::End => named("end"),
        KeyCode::PageUp => named("pageup"),
        KeyCode::PageDown => named("pagedown"),
        KeyCode::Function(n) => named(&format!("f{n}")),
    })
}

/// A live keystroke as a token (through the engine's key mapping, so a
/// shifted letter is the letter typed). `None` for ⌘ and ⌥ chords, which
/// stay the ⌘ layer's.
pub fn token_of_keystroke(keystroke: &Keystroke) -> Option<Token> {
    crate::vim_mode::key_of(keystroke).and_then(|key| token_of_key(&key))
}

/// Tokens as which-key and the palette write them: `Space w v`, `⌃W l`,
/// `g T`, `\ w v`.
pub fn label(tokens: &[Token]) -> String {
    tokens.iter().map(|t| token_label(t)).collect::<Vec<_>>().join(" ")
}

/// One token's label: `ctrl-w` → `⌃W`, `space` → `Space`, `shift-left` → `⇧←`.
pub fn token_label(token: &str) -> String {
    let mut out = String::new();
    let mut rest = token;
    loop {
        let Some(at) = rest.find('-').filter(|at| *at > 0 && at + 1 < rest.len()) else { break };
        match &rest[..at] {
            "ctrl" => out.push('⌃'),
            "alt" => out.push('⌥'),
            "shift" => out.push('⇧'),
            "cmd" => out.push('⌘'),
            _ => break,
        }
        rest = &rest[at + 1..];
    }
    let ctrl = out.contains('⌃');
    out.push_str(&match rest {
        "space" => "Space".to_owned(),
        "escape" => "Esc".to_owned(),
        "enter" => "↵".to_owned(),
        "tab" => "⇥".to_owned(),
        "backspace" => "⌫".to_owned(),
        "left" => "←".to_owned(),
        "right" => "→".to_owned(),
        "up" => "↑".to_owned(),
        "down" => "↓".to_owned(),
        k if ctrl => k.to_uppercase(),
        k if k.len() > 1 && k.starts_with('f') => k.to_uppercase(),
        k => k.to_owned(),
    });
    out
}

/// A registry key string's Vim label (`space w v` → `Space w v`).
pub fn keys_label(keys: &str) -> String {
    label(&tokens_of(keys))
}

// ---- the table -----------------------------------------------------------

/// One Vim key.
#[derive(Clone, Debug)]
pub struct Entry {
    pub tokens: Vec<Token>,
    /// The gpui action's name; `None` unbinds (`keymap.json`'s `null`).
    pub action: Option<String>,
    /// The registry id (the title comes from it).
    pub id: Option<&'static str>,
    pub title: Option<&'static str>,
    pub context: Option<String>,
    predicate: Option<Rc<KeyBindingContextPredicate>>,
    /// Later entries win at the same depth (gpui's rule).
    order: usize,
    pub from_user: bool,
}

/// Every Vim key, and the names of the leader's groups.
#[derive(Default)]
pub struct Table {
    entries: Vec<Entry>,
    /// `space w` → "panes" (`keymap::defaults::vim_groups`).
    groups: HashMap<Vec<Token>, &'static str>,
}

/// The next key after a prefix, for which-key.
#[derive(Clone, Debug)]
pub struct Next<'a> {
    pub token: Token,
    /// The command it completes, if it completes one.
    pub entry: Option<&'a Entry>,
    /// How many commands lie under it (a group's size).
    pub members: usize,
    /// A group's name, when the prefix it makes has one.
    pub group: Option<&'static str>,
}

/// What a prefix does in a context.
#[derive(Debug, Default)]
pub struct Lookup<'a> {
    /// The command these keys complete.
    pub exact: Option<&'a Entry>,
    /// Keys that continue them, in a stable order.
    pub next: Vec<Next<'a>>,
}

impl Lookup<'_> {
    pub fn is_empty(&self) -> bool {
        self.exact.is_none() && self.next.is_empty()
    }
}

impl Table {
    /// The plan's Vim-layer bindings (`Planned::vim_layer`), in its order,
    /// with titles from the registry, and the leader groups' names.
    pub fn new(plan: &[Planned], registry: &crate::keymap::Registry) -> Table {
        let mut entries = Vec::new();
        for (order, p) in plan.iter().enumerate().filter(|(_, p)| p.vim_layer) {
            let predicate = match p.context.as_deref().map(KeyBindingContextPredicate::parse) {
                None => None,
                Some(Ok(predicate)) => Some(Rc::new(predicate)),
                Some(Err(error)) => {
                    log::error!("vim layer: context of {}: {error}", p.keys);
                    continue;
                }
            };
            let title = p.id.and_then(|id| registry.get(id)).map(|a| a.title);
            entries.push(Entry {
                tokens: tokens_of(&p.keys),
                action: p.action.clone(),
                id: p.id,
                title,
                context: p.context.clone(),
                predicate,
                order,
                from_user: p.from_user,
            });
        }
        let groups = crate::keymap::defaults::vim_groups().into_iter().map(|(keys, name)| (tokens_of(keys), name)).collect();
        Table { entries, groups }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// A group's name (`space w` → "panes").
    pub fn group(&self, prefix: &[Token]) -> Option<&'static str> {
        self.groups.get(prefix).copied()
    }

    /// The groups' prefixes and names.
    pub fn groups(&self) -> impl Iterator<Item = (&Vec<Token>, &&'static str)> {
        self.groups.iter()
    }

    /// What `typed` does with focus `focus` on the element whose context
    /// stack is `contexts` (outermost first, as gpui's `context_stack`).
    ///
    /// - Text focus: nothing (only ⌘ keys and Escape reach the app there).
    /// - Outside the pane workspace (a dialog, the palette): nothing.
    /// - Space and `\` are the leader everywhere (Macklin, November 3,
    ///   2026: the leader never changes with the pane). On the canvases
    ///   ([`TAP_LEADER_VIEWS`]) Space reaches the layer only as a tap, from
    ///   the canvas (`vim_layer::leader`), since holding it pans.
    /// - Among bindings of one key sequence the deeper context wins, then
    ///   the later binding (gpui's precedence); a `null` winner unbinds it.
    pub fn lookup(&self, typed: &[Token], contexts: &[KeyContext], focus: Focus) -> Lookup<'_> {
        if focus == Focus::Text || typed.is_empty() || !contexts.iter().any(|c| c.contains("PaneWorkspace")) {
            return Lookup::default();
        }
        let mut typed = typed.to_vec();
        match typed[0].as_str() {
            LOCAL_LEADER => typed[0] = LEADER.to_owned(),
            _ => {}
        }
        let mut stack = contexts.to_vec();
        if focus == Focus::OwnKeys {
            stack.push(KeyContext::parse(OWN_KEYS).unwrap_or_default());
        }
        // The winner of each full sequence starting with `typed`.
        let mut winners: HashMap<&[Token], (usize, usize, &Entry)> = HashMap::new();
        for entry in self.entries.iter().filter(|e| e.tokens.len() >= typed.len() && e.tokens[..typed.len()] == typed[..]) {
            let depth = match &entry.predicate {
                Some(predicate) => match predicate.depth_of(&stack) {
                    Some(depth) => depth,
                    None => continue,
                },
                None => stack.len(),
            };
            let key = (depth, entry.order);
            match winners.get(entry.tokens.as_slice()) {
                Some((d, o, _)) if (*d, *o) > key => {}
                _ => {
                    winners.insert(entry.tokens.as_slice(), (depth, entry.order, entry));
                }
            }
        }
        let mut lookup = Lookup::default();
        let mut next: Vec<Next> = Vec::new();
        let mut live: Vec<&Entry> = winners.into_values().map(|(_, _, e)| e).filter(|e| e.action.is_some()).collect();
        live.sort_by_key(|e| e.order);
        for entry in live {
            if entry.tokens.len() == typed.len() {
                lookup.exact = Some(entry);
                continue;
            }
            let token = &entry.tokens[typed.len()];
            let completes = entry.tokens.len() == typed.len() + 1;
            match next.iter_mut().find(|n| &n.token == token) {
                Some(n) => {
                    n.members += 1;
                    if completes {
                        n.entry = Some(entry);
                    }
                }
                None => {
                    let mut prefix = typed.clone();
                    prefix.push(token.clone());
                    next.push(Next {
                        token: token.clone(),
                        entry: completes.then_some(entry),
                        members: 1,
                        group: self.groups.get(&prefix).copied(),
                    });
                }
            }
        }
        // Letters before symbols, lower before upper, as which-key sorts.
        next.sort_by(|a, b| sort_key(&a.token).cmp(&sort_key(&b.token)));
        lookup.next = next;
        lookup
    }
}

fn sort_key(token: &str) -> (u8, String, bool) {
    let first = token.chars().next().unwrap_or(' ');
    let class = if token.len() == 1 && first.is_ascii_alphabetic() {
        0
    } else if token.len() == 1 && first.is_ascii_digit() {
        1
    } else if token.len() == 1 {
        2
    } else {
        3
    };
    (class, token.to_ascii_lowercase(), first.is_ascii_uppercase())
}
