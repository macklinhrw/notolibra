//! Link targets: which URLs become links, and where they go.

use std::path::PathBuf;

use crate::convert::SOFT;
use crate::{Inline, Link, LinkTarget};

/// Where a link destination goes, or `None` for targets that must stay text:
/// `command:` (runs editor commands), `data:`, `javascript:`, and anything
/// without a scheme (relative paths, unresolved intra-doc links).
pub fn target(url: &str) -> Option<LinkTarget> {
    let url = url.trim();
    let scheme_end = url.find(':')?;
    let scheme = url[..scheme_end].to_ascii_lowercase();
    if scheme.is_empty() || !scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        return None;
    }
    match scheme.as_str() {
        "http" | "https" if url[scheme_end..].starts_with("://") && url.len() > scheme_end + 3 => Some(LinkTarget::Web(url.to_string())),
        "file" => file_target(&url[scheme_end + 1..]),
        "jdt" => Some(LinkTarget::Server(url.to_string())),
        _ => None,
    }
}

/// A `file:` URL's path (percent-decoded) and the line and column its
/// fragment names.
fn file_target(rest: &str) -> Option<LinkTarget> {
    let (rest, fragment) = match rest.split_once('#') {
        Some((r, f)) => (r, Some(f)),
        None => (rest, None),
    };
    let rest = rest.split('?').next().unwrap_or(rest);
    let path = match rest.strip_prefix("//") {
        // `file://host/path`: only the local host means this machine.
        Some(after) => {
            let slash = after.find('/').unwrap_or(after.len());
            let host = &after[..slash];
            if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
                return None;
            }
            &after[slash..]
        }
        None => rest,
    };
    if path.is_empty() {
        return None;
    }
    let (line, column) = fragment.map(parse_fragment).unwrap_or((None, None));
    Some(LinkTarget::File { path: PathBuf::from(percent_decode(path)), line, column })
}

/// A line and column from a file link's fragment, VS Code's forms
/// (`^L?(\d+)(?:,(\d+))?(-L?(\d+)(?:,(\d+))?)?`): `L12`, `12,5`,
/// `L12,5`, `12,5-12,10`. The range's end isn't needed to open the file.
pub fn parse_fragment(fragment: &str) -> (Option<u32>, Option<u32>) {
    let rest = fragment.strip_prefix('L').unwrap_or(fragment);
    let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
    let n = digits(rest);
    if n == 0 {
        return (None, None);
    }
    let line = rest[..n].parse().ok();
    let rest = &rest[n..];
    let column = rest.strip_prefix(',').and_then(|r| {
        let n = digits(r);
        (n > 0).then(|| r[..n].parse().ok()).flatten()
    });
    (line, column)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 3 <= bytes.len()
            && bytes[i + 1].is_ascii_hexdigit()
            && bytes[i + 2].is_ascii_hexdigit()
            && let Ok(b) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Bare `http(s)://` URLs in prose as links (GFM's URL literals, which the
/// parser leaves to its caller): `*@see* — https://example.com/docs`.
pub(crate) fn linkify(inlines: Vec<Inline>) -> Vec<Inline> {
    let mut out = Vec::with_capacity(inlines.len());
    for inline in inlines {
        match inline {
            Inline::Text(t) if t != SOFT && t.contains("://") => split_urls(&t, &mut out),
            Inline::Emphasis(c) => out.push(Inline::Emphasis(linkify(c))),
            Inline::Strong(c) => out.push(Inline::Strong(linkify(c))),
            Inline::Strike(c) => out.push(Inline::Strike(linkify(c))),
            other => out.push(other),
        }
    }
    out
}

fn split_urls(text: &str, out: &mut Vec<Inline>) {
    let mut rest = text;
    loop {
        let found = ["https://", "http://"].iter().filter_map(|p| find_url_start(rest, p)).min();
        let Some(start) = found else { break };
        let tail = &rest[start..];
        let mut end = tail.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`')).unwrap_or(tail.len());
        // Trailing punctuation ends the sentence, not the URL; a closing
        // bracket belongs to the URL only if it opened one.
        loop {
            let url = &tail[..end];
            let Some(last) = url.chars().last() else { break };
            let unbalanced = |open: char, close: char| last == close && url.matches(close).count() > url.matches(open).count();
            if matches!(last, '.' | ',' | ':' | ';' | '!' | '?' | '\'' | '*' | '_') || unbalanced('(', ')') || unbalanced('[', ']') {
                end -= last.len_utf8();
            } else {
                break;
            }
        }
        let url = &tail[..end];
        let Some(link_target) = target(url) else {
            push_text(out, &rest[..start + end.max(1)]);
            rest = &rest[start + end.max(1)..];
            continue;
        };
        push_text(out, &rest[..start]);
        out.push(Inline::Link(Link { text: vec![Inline::Text(url.to_string())], target: link_target }));
        rest = &tail[end..];
    }
    push_text(out, rest);
}

fn find_url_start(text: &str, prefix: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(at) = text[from..].find(prefix) {
        let at = from + at;
        if text[..at].chars().last().is_none_or(|c| !c.is_alphanumeric()) {
            return Some(at);
        }
        from = at + prefix.len();
    }
    None
}

fn push_text(out: &mut Vec<Inline>, text: &str) {
    if !text.is_empty() {
        crate::text::merge_push(out, Inline::Text(text.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets() {
        assert_eq!(target("https://pkg.go.dev/fmt#Println"), Some(LinkTarget::Web("https://pkg.go.dev/fmt#Println".into())));
        assert_eq!(
            target("file:///a/%40typescript/lib.es5.d.ts#731,5-731,8"),
            Some(LinkTarget::File { path: "/a/@typescript/lib.es5.d.ts".into(), line: Some(731), column: Some(5) })
        );
        assert_eq!(target("file:///x.ts#L12,5"), Some(LinkTarget::File { path: "/x.ts".into(), line: Some(12), column: Some(5) }));
        assert_eq!(target("file:///X.java#12"), Some(LinkTarget::File { path: "/X.java".into(), line: Some(12), column: None }));
        assert_eq!(target("file://localhost/x"), Some(LinkTarget::File { path: "/x".into(), line: None, column: None }));
        assert_eq!(target("file://elsewhere/x"), None);
        assert_eq!(
            target("jdt://contents/java.base/java.lang/String.class"),
            Some(LinkTarget::Server("jdt://contents/java.base/java.lang/String.class".into()))
        );
        for dropped in [
            "command:_typescript.openJsDocLink?x",
            "data:text/html,hi",
            "javascript:alert(1)",
            "foo/bar.md",
            "`u32::checked_add`",
            "#anchor",
            "mailto:a@b.c",
            "https://",
        ] {
            assert_eq!(target(dropped), None, "{dropped}");
        }
    }

    #[test]
    fn fragments() {
        assert_eq!(parse_fragment("L12"), (Some(12), None));
        assert_eq!(parse_fragment("12,5-12,10"), (Some(12), Some(5)));
        assert_eq!(parse_fragment("L3,1-L4,2"), (Some(3), Some(1)));
        assert_eq!(parse_fragment("section"), (None, None));
    }

    #[test]
    fn bare_urls() {
        let out = linkify(vec![Inline::Text("see https://example.com/docs. And (https://a.b/c_(d)).".into())]);
        assert_eq!(
            out,
            vec![
                Inline::Text("see ".into()),
                Inline::Link(Link {
                    text: vec![Inline::Text("https://example.com/docs".into())],
                    target: LinkTarget::Web("https://example.com/docs".into())
                }),
                Inline::Text(". And (".into()),
                Inline::Link(Link {
                    text: vec![Inline::Text("https://a.b/c_(d)".into())],
                    target: LinkTarget::Web("https://a.b/c_(d)".into())
                }),
                Inline::Text(").".into()),
            ]
        );
    }
}
