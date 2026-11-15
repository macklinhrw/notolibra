//! Markdown source view colours: `@lezer/markdown`'s style tags
//! (`markdownHighlighting` and the GFM, Subscript and Superscript
//! extensions) through `syntaxStyle` in src/settings/editor-theme.ts, which
//! is One Dark's highlight style with its colours replaced by the theme's
//! syntax roles.
//!
//! Classes combine as `highlightTree` combines them: a tag written `X/...`
//! carries to the node's descendants, which add their own; colours then
//! resolve as the CSS does, the later One Dark rule winning.

use code_highlight::TokenClass;
use markdown::{Node, NodeKind, Tree};

/// One Dark's rules that Markdown's tags reach, in definition order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Rule {
    /// `tags.character` (coral).
    Name = 1,
    /// `tags.labelName` (malibu).
    Function = 2,
    /// `tags.url`, `tags.escape`, `tags.link` (cyan).
    Operator = 6,
    /// `tags.comment` (stone).
    Comment = 7,
    Strong = 8,
    Emphasis = 9,
    Strike = 10,
    /// `tags.link`: stone, underlined.
    Link = 11,
    /// `tags.heading`: bold coral.
    Heading = 12,
    /// `tags.atom` (whiskey).
    Atom = 13,
    /// `tags.processingInstruction`, `tags.string` (sage).
    String = 14,
}

/// A run's resolved look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpanStyle {
    pub color: Option<TokenClass>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
}

fn resolve(rules: &[Rule]) -> SpanStyle {
    let mut style = SpanStyle::default();
    let mut color_rule: Option<Rule> = None;
    let mut set_color = |rule: Rule, color: TokenClass, style: &mut SpanStyle| {
        if color_rule.is_none_or(|r| rule > r) {
            color_rule = Some(rule);
            style.color = Some(color);
        }
    };
    for &rule in rules {
        match rule {
            Rule::Name => set_color(rule, TokenClass::Name, &mut style),
            Rule::Function => set_color(rule, TokenClass::Function, &mut style),
            Rule::Operator => set_color(rule, TokenClass::Operator, &mut style),
            Rule::Comment => set_color(rule, TokenClass::Comment, &mut style),
            Rule::Strong => style.bold = true,
            Rule::Emphasis => style.italic = true,
            Rule::Strike => style.strike = true,
            Rule::Link => {
                set_color(rule, TokenClass::Comment, &mut style);
                style.underline = true;
            }
            Rule::Heading => {
                set_color(rule, TokenClass::Name, &mut style);
                style.bold = true;
            }
            Rule::Atom => set_color(rule, TokenClass::Number, &mut style),
            Rule::String => set_color(rule, TokenClass::String, &mut style),
        }
    }
    style
}

/// A node's own rules and whether they carry to its descendants (`/...`).
fn tags(kind: NodeKind) -> (&'static [Rule], bool) {
    use NodeKind::*;
    match kind {
        ATXHeading1 | ATXHeading2 | ATXHeading3 | ATXHeading4 | ATXHeading5 | ATXHeading6 | SetextHeading1 | SetextHeading2 => {
            (&[Rule::Heading], true)
        }
        TableHeader => (&[Rule::Heading], true),
        Comment | CommentBlock => (&[Rule::Comment], false),
        Escape => (&[Rule::Operator], false),
        Entity | Emoji => (&[Rule::Name], false),
        Emphasis => (&[Rule::Emphasis], true),
        StrongEmphasis => (&[Rule::Strong], true),
        // `tags.link` is in both the cyan rule and the link rule.
        Link | Image => (&[Rule::Operator, Rule::Link], true),
        URL | Autolink => (&[Rule::Operator], false),
        HeaderMark | HardBreak | QuoteMark | ListMark | LinkMark | EmphasisMark | CodeMark | StrikethroughMark | TableDelimiter
        | SuperscriptMark | SubscriptMark => (&[Rule::String], false),
        CodeInfo | LinkLabel => (&[Rule::Function], false),
        LinkTitle => (&[Rule::String], false),
        Strikethrough => (&[Rule::Strike], true),
        TaskMarker => (&[Rule::Atom], false),
        _ => (&[], false),
    }
}

/// The styled runs of the document, in order, without gaps of plain text.
pub fn highlight(text: &str, tree: &Tree) -> Vec<(u32, u32, SpanStyle)> {
    highlight_in(text, tree, 0..tree.top_level().len())
}

/// [`highlight`] for the top-level blocks `children` (indices into
/// `Tree::top_level`): the document itself has no style, so what lies
/// between blocks is never styled and blocks are styled alone.
pub fn highlight_in(text: &str, tree: &Tree, children: std::ops::Range<usize>) -> Vec<(u32, u32, SpanStyle)> {
    let mut out: Vec<(u32, u32, SpanStyle)> = Vec::new();
    let mut push = |from: u32, to: u32, rules: &[Rule]| {
        if from >= to || rules.is_empty() {
            return;
        }
        let style = resolve(rules);
        if style == SpanStyle::default() {
            return;
        }
        match out.last_mut() {
            Some(last) if last.1 == from && last.2 == style => last.1 = to,
            _ => out.push((from, to, style)),
        }
    };
    fn visit(node: Node<'_>, inherited: &[Rule], push: &mut dyn FnMut(u32, u32, &[Rule])) {
        let (own, carries) = tags(node.kind());
        let mut classes: Vec<Rule> = inherited.to_vec();
        classes.extend_from_slice(own);
        let for_children: Vec<Rule> = if carries { classes.clone() } else { inherited.to_vec() };
        let mut at = node.from();
        for child in node.children() {
            push(at, child.from(), &classes);
            visit(child, &for_children, push);
            at = child.to().max(at);
        }
        push(at, node.to(), &classes);
    }
    let _ = text;
    debug_assert!(tags(NodeKind::Document).0.is_empty() && !tags(NodeKind::Document).1);
    for &index in &tree.top_level()[children] {
        visit(tree.node(index), &[], &mut push);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn styles(text: &str) -> Vec<(String, SpanStyle)> {
        highlight(text, &markdown::parse(text))
            .into_iter()
            .map(|(from, to, style)| (text[from as usize..to as usize].to_owned(), style))
            .collect()
    }

    #[test]
    fn markdown_roles() {
        let s = styles("# Title");
        // `#` is sage (processingInstruction, the later rule) and still bold.
        assert_eq!(s[0].0, "#");
        assert_eq!(s[0].1, SpanStyle { color: Some(TokenClass::String), bold: true, ..Default::default() });
        assert_eq!(s[1].0, " Title");
        assert_eq!(s[1].1, SpanStyle { color: Some(TokenClass::Name), bold: true, ..Default::default() });
        let s = styles("a [link](http://x) b");
        let label = s.iter().find(|(t, _)| t == "link").unwrap();
        assert_eq!(label.1, SpanStyle { color: Some(TokenClass::Comment), underline: true, ..Default::default() });
        let url = s.iter().find(|(t, _)| t == "http://x").unwrap();
        assert_eq!(url.1.color, Some(TokenClass::Comment));
        assert!(url.1.underline);
        let s = styles("*em* and **strong**");
        assert!(s.iter().any(|(t, st)| t == "em" && st.italic && st.color.is_none()));
        assert!(s.iter().any(|(t, st)| t == "strong" && st.bold));
    }
}
