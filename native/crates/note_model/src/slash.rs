//! The `/` command menu and the `((` block-reference trigger
//! (`blockCommands` in `src/editor/block-commands.ts`, the catalog in
//! `src/blocks/commands.ts`).

use markdown::{NodeKind, Tree};

/// What accepting a command does (`EditorCommand`'s `block`, `insert` or
/// `action`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandKind {
    /// Choose a block to reference, embed or quote (`block`).
    Block(ReferenceKind),
    /// Replace the query with `insert`, the caret `cursor` bytes into it
    /// (the whole insertion when `None`).
    Insert {
        insert: &'static str,
        cursor: Option<usize>,
    },
    /// Ask the note pane to create a drawing or artboard and insert its embed.
    Drawing,
    Artboard,
    /// Ask the note pane to make a score and embed it, to write in place.
    Score,
    /// Insert template (⌥⇧⌘T): the query goes, and the template chooser opens.
    Template,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReferenceKind {
    Reference,
    Embed,
    Quote,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditorCommand {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub keywords: &'static str,
    pub kind: CommandKind,
}

/// `editorCommands`, in order.
pub const EDITOR_COMMANDS: &[EditorCommand] = &[
    EditorCommand {
        id: "block-reference",
        label: "Block reference",
        description: "Link to a live passage",
        keywords: "link reference block",
        kind: CommandKind::Block(ReferenceKind::Reference),
    },
    EditorCommand {
        id: "block-embed",
        label: "Block embed",
        description: "Show and edit a source branch",
        keywords: "embed transclude block",
        kind: CommandKind::Block(ReferenceKind::Embed),
    },
    EditorCommand {
        id: "block-quote",
        label: "Quote from a block",
        description: "Independent text with a source link",
        keywords: "copy quote block",
        kind: CommandKind::Block(ReferenceKind::Quote),
    },
    EditorCommand {
        id: "heading",
        label: "Heading",
        description: "Start a section",
        keywords: "heading title h2",
        kind: CommandKind::Insert { insert: "## ", cursor: None },
    },
    EditorCommand {
        id: "task",
        label: "Task",
        description: "Add a checkbox",
        keywords: "todo checkbox task",
        kind: CommandKind::Insert { insert: "- [ ] ", cursor: None },
    },
    EditorCommand {
        id: "code",
        label: "Code block",
        description: "Write a fenced code block",
        keywords: "code fenced",
        kind: CommandKind::Insert { insert: "```\n\n```", cursor: Some(4) },
    },
    EditorCommand {
        id: "music",
        label: "Music",
        description: "Write sheet music here, as in Dorico",
        keywords: "music sheet notation score staff notes melody chords lilypond dorico engraving",
        kind: CommandKind::Score,
    },
    EditorCommand {
        id: "divider",
        label: "Divider",
        description: "Separate sections",
        keywords: "divider rule separator",
        kind: CommandKind::Insert { insert: "---\n", cursor: None },
    },
    EditorCommand {
        id: "drawing",
        label: "Drawing",
        description: "Sketch on a new canvas, embedded here",
        keywords: "drawing sketch canvas whiteboard diagram tldraw excalidraw",
        kind: CommandKind::Drawing,
    },
    EditorCommand {
        id: "artboard",
        label: "Artboard",
        description: "Gather reference images on a new board, embedded here",
        keywords: "artboard reference board images moodboard pureref",
        kind: CommandKind::Artboard,
    },
    EditorCommand {
        id: "template",
        label: "Template",
        description: "Insert one of your templates",
        keywords: "template snippet boilerplate",
        kind: CommandKind::Template,
    },
];

/// `matchingCommands(query)`: every whitespace-separated term must occur in
/// the label or keywords (case-insensitive). An empty query's single empty
/// term matches everything.
pub fn matching_commands(query: &str, available: impl Fn(&EditorCommand) -> bool) -> Vec<&'static EditorCommand> {
    let lower = query.trim().to_lowercase();
    let terms: Vec<&str> = lower.split_whitespace().collect();
    EDITOR_COMMANDS
        .iter()
        .filter(|command| available(command))
        .filter(|command| {
            let haystack = format!("{} {}", command.label, command.keywords).to_lowercase();
            terms.iter().all(|term| haystack.contains(term))
        })
        .collect()
}

/// What the text before an empty selection's caret triggers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// `((query`: choose a block to reference; `to` includes a `))` the
    /// pairing inserted after the caret.
    Block { from: usize, to: usize, query: String },
    /// `/query`: the command menu, replacing `from..to`.
    Slash { from: usize, to: usize, query: String },
}

/// The trigger at `caret`, as `update` finds it: nothing inside inline or
/// fenced code; `((` (only right after typing, `doc_changed`) before `/`.
pub fn trigger(text: &str, tree: &Tree, caret: usize, doc_changed: bool) -> Option<Trigger> {
    let mut node = Some(tree.resolve_inner(caret as u32, -1));
    while let Some(n) = node {
        if matches!(n.kind(), NodeKind::InlineCode | NodeKind::FencedCode | NodeKind::CodeBlock) {
            return None;
        }
        node = n.parent();
    }
    let line_start = text[..caret].rfind('\n').map_or(0, |i| i + 1);
    let before = &text[line_start..caret];
    // /(?:^|\s)\(\(([^()\n]*)$/
    if doc_changed && let Some(open) = before.rfind("((") {
        let query = &before[open + 2..];
        let boundary = open == 0 || before[..open].ends_with(char::is_whitespace);
        if boundary && !query.contains(['(', ')']) {
            let paired = if text[caret..].starts_with("))") { 2 } else { 0 };
            return Some(Trigger::Block { from: caret - query.len() - 2, to: caret + paired, query: query.to_owned() });
        }
    }
    // /(?:^|\s)\/([\w -]*)$/ — `\w` is ASCII in JS.
    let slash = before.rfind('/')?;
    let query = &before[slash + 1..];
    let boundary = slash == 0 || before[..slash].ends_with(char::is_whitespace);
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == ' ' || c == '-';
    (boundary && query.chars().all(word)).then(|| Trigger::Slash { from: caret - query.len() - 1, to: caret, query: query.to_owned() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Option<Trigger> {
        let caret = text.find('|').unwrap();
        let text = text.replace('|', "");
        trigger(&text, &markdown::parse(&text), caret, true)
    }

    #[test]
    fn slash_queries() {
        assert_eq!(at("/|"), Some(Trigger::Slash { from: 0, to: 1, query: String::new() }));
        assert_eq!(at("text /co|"), Some(Trigger::Slash { from: 5, to: 8, query: "co".into() }));
        assert_eq!(at("a/b|"), None);
        assert_eq!(at("`code /x|`"), None);
        assert_eq!(at("x /a.b|"), None);
        assert_eq!(at("- /code block|"), Some(Trigger::Slash { from: 2, to: 13, query: "code block".into() }));
    }

    #[test]
    fn block_queries() {
        assert_eq!(at("see ((foo|))"), Some(Trigger::Block { from: 4, to: 11, query: "foo".into() }));
        assert_eq!(at("((|"), Some(Trigger::Block { from: 0, to: 2, query: String::new() }));
        assert_eq!(at("x((a|"), None);
    }

    #[test]
    fn matching() {
        let ids = |q: &str| matching_commands(q, |_| true).iter().map(|c| c.id).collect::<Vec<_>>();
        assert_eq!(ids("").len(), EDITOR_COMMANDS.len());
        assert_eq!(ids("code"), vec!["code"]);
        assert_eq!(ids("block"), vec!["block-reference", "block-embed", "block-quote", "code"]);
        assert_eq!(ids("TODO"), vec!["task"]);
        assert_eq!(ids("ref board"), vec!["artboard"]);
        assert_eq!(ids("music"), vec!["music"]);
        assert_eq!(ids("sheet"), vec!["music"]);
    }
}
