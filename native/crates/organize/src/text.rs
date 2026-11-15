//! Inline Markdown for one-line task titles (`src/tasks/TaskText.tsx`):
//! links, tags, code and simple emphasis, as spans for the views to draw.

use fancy_regex::Regex;
use std::sync::OnceLock;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Span {
    Text(String),
    Code(String),
    /// A wiki link: its target and the text shown.
    Wiki {
        target: String,
        label: String,
    },
    /// A Markdown link or bare URL.
    Link {
        href: String,
        label: String,
    },
    /// `#tag`, without the `#` in `tag`.
    Tag(String),
    Strong(String),
    Em(String),
    Strike(String),
    Mark(String),
}

impl Span {
    /// The text the span shows.
    pub fn text(&self) -> &str {
        match self {
            Span::Text(t) | Span::Code(t) | Span::Strong(t) | Span::Em(t) | Span::Strike(t) | Span::Mark(t) => t,
            Span::Wiki { label, .. } | Span::Link { label, .. } => label,
            Span::Tag(tag) => tag,
        }
    }
}

fn pattern() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        let w = "A-Za-z0-9_";
        Regex::new(
            &[
                r"(?P<code>`[^`]+`)".to_owned(),
                r"(?P<wiki>\[\[(?P<target>[^\]|]+)(?:\|(?P<alias>[^\]]+))?\]\])".to_owned(),
                r"(?P<link>\[(?P<label>[^\]]+)\]\((?P<href>[^)\s]+)\))".to_owned(),
                r"(?P<url>https?://[^\s)]+)".to_owned(),
                r"(?P<tag>(?:^|(?<=\s))#[\p{L}\p{N}_\-/]*[\p{L}_\-/][\p{L}\p{N}_\-/]*)".to_owned(),
                r"(?P<strong>\*\*[^*]+\*\*|__[^_]+__)".to_owned(),
                format!(r"(?P<em>(?<![*{w}])\*[^*\s][^*]*\*(?![*{w}])|(?<![_{w}])_[^_\s][^_]*_(?![_{w}]))"),
                r"(?P<strike>~~[^~]+~~)".to_owned(),
                r"(?P<mark>==[^=]+==)".to_owned(),
            ]
            .join("|"),
        )
        .expect("a valid inline pattern")
    })
}

fn inner(text: &str, cut: usize) -> String {
    text[cut..text.len() - cut].to_owned()
}

/// `TaskText`'s parts.
pub fn spans(text: &str) -> Vec<Span> {
    let mut parts = Vec::new();
    let mut at = 0;
    for captures in pattern().captures_iter(text).flatten() {
        let whole = captures.get(0).expect("a match");
        if whole.start() > at {
            parts.push(Span::Text(text[at..whole.start()].to_owned()));
        }
        let group = |name: &str| captures.name(name).map(|m| m.as_str());
        let span = if let Some(code) = group("code") {
            Span::Code(inner(code, 1))
        } else if group("wiki").is_some() {
            let target = group("target").unwrap_or_default().to_owned();
            let label = group("alias").map(str::to_owned).unwrap_or_else(|| {
                let shown = target.replacen("#^", " › ", 1);
                if shown != target { shown } else { target.replacen('#', " › ", 1) }
            });
            Span::Wiki { target, label }
        } else if group("link").is_some() {
            Span::Link { href: group("href").unwrap_or_default().to_owned(), label: group("label").unwrap_or_default().to_owned() }
        } else if let Some(url) = group("url") {
            Span::Link { href: url.to_owned(), label: url.to_owned() }
        } else if let Some(tag) = group("tag") {
            Span::Tag(tag[1..].to_owned())
        } else if let Some(strong) = group("strong") {
            Span::Strong(inner(strong, 2))
        } else if let Some(em) = group("em") {
            Span::Em(inner(em, 1))
        } else if let Some(strike) = group("strike") {
            Span::Strike(inner(strike, 2))
        } else if let Some(mark) = group("mark") {
            Span::Mark(inner(mark, 2))
        } else {
            Span::Text(whole.as_str().to_owned())
        };
        parts.push(span);
        at = whole.end();
    }
    if at < text.len() {
        parts.push(Span::Text(text[at..].to_owned()));
    }
    parts
}

/// The text a title shows, spans flattened (for measuring and plain lists).
pub fn plain(text: &str) -> String {
    spans(text)
        .iter()
        .map(|s| match s {
            Span::Tag(tag) => format!("#{tag}"),
            other => other.text().to_owned(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_inline_markdown() {
        assert_eq!(
            spans("Call [[Mom|mom]] about #family **soon** and `code`"),
            vec![
                Span::Text("Call ".into()),
                Span::Wiki { target: "Mom".into(), label: "mom".into() },
                Span::Text(" about ".into()),
                Span::Tag("family".into()),
                Span::Text(" ".into()),
                Span::Strong("soon".into()),
                Span::Text(" and ".into()),
                Span::Code("code".into()),
            ]
        );
        assert_eq!(spans("See [[Note#^abc]]")[1], Span::Wiki { target: "Note#^abc".into(), label: "Note › abc".into() });
        assert_eq!(spans("a#b")[0], Span::Text("a#b".into()));
        assert_eq!(spans("Issue #42"), vec![Span::Text("Issue #42".into())]);
        assert_eq!(spans("go https://x.org/a now")[1], Span::Link { href: "https://x.org/a".into(), label: "https://x.org/a".into() });
        assert_eq!(spans("an *em* and _also_ ==hi== ~~no~~")[1], Span::Em("em".into()));
        assert_eq!(plain("Read #books **now**"), "Read #books now");
    }
}
