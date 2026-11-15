//! `resolveURL` from `src/epub/vendor/epub.js` (foliate-js revision
//! 78914aef4466eb960965702401634c2cb348e9b1, MIT, Copyright (c) 2022 John
//! Factotum): an archive path resolved against another archive path through
//! the WHATWG URL parser, then `decodeURI`d.
//!
//! The JavaScript builds `new URL(url, 'https://invalid.invalid/' + base)`,
//! clears the query, strips the fake origin and decodes. Only what that
//! round trip can change is reproduced here: tab and newline removal, the
//! trimming of C0 controls and spaces, `\` as `/`, dot segments (including
//! `%2e`), the base directory, the dropped query and the kept fragment.
//! Percent-encoding is skipped because `decodeURI` undoes it for every
//! character the parser would encode. Inputs with a scheme or an authority
//! keep their own path (only the query is dropped; hosts are lowercased
//! but not otherwise validated), and a base containing `:` (where the
//! JavaScript returns a URL object) is treated like any other base.

use crate::js;

/// Removes leading/trailing C0 controls and spaces, and every tab and newline.
fn clean(s: &str) -> String {
    s.trim_matches(|c: char| c <= ' ').chars().filter(|c| !matches!(c, '\t' | '\n' | '\r')).collect()
}

/// `^[A-Za-z][A-Za-z0-9+.-]*:`
fn has_scheme(s: &str) -> bool {
    let mut chars = s.chars();
    if !chars.next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    for c in chars {
        if c == ':' {
            return true;
        }
        if !(c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-')) {
            return false;
        }
    }
    false
}

/// Splits `path?query#fragment`.
fn split(s: &str) -> (&str, Option<&str>, Option<&str>) {
    let (rest, fragment) = match s.split_once('#') {
        Some((rest, fragment)) => (rest, Some(fragment)),
        None => (s, None),
    };
    let (path, query) = match rest.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (rest, None),
    };
    (path, query, fragment)
}

fn is_single_dot(segment: &str) -> bool {
    segment == "." || segment.eq_ignore_ascii_case("%2e")
}

fn is_double_dot(segment: &str) -> bool {
    matches!(segment.to_ascii_lowercase().as_str(), ".." | ".%2e" | "%2e." | "%2e%2e")
}

/// The WHATWG path state over `input`'s segments, appended to `path`.
fn push_segments(path: &mut Vec<String>, input: &str) {
    let segments: Vec<&str> = input.split(['/', '\\']).collect();
    for (index, segment) in segments.iter().enumerate() {
        let last = index + 1 == segments.len();
        if is_double_dot(segment) {
            path.pop();
            if last {
                path.push(String::new());
            }
        } else if is_single_dot(segment) {
            if last {
                path.push(String::new());
            }
        } else {
            path.push((*segment).to_owned());
        }
    }
}

/// `resolveURL(url, relativeTo)`: falls back to `url` itself where the
/// JavaScript catches an error (`decodeURI` of a malformed escape).
pub(crate) fn resolve_url(url: &str, relative_to: &str) -> String {
    let input = clean(url);
    if has_scheme(&input) {
        // An absolute URL: only the query is dropped.
        let (rest, fragment) = input.split_once('#').map_or((input.as_str(), None), |(rest, fragment)| (rest, Some(fragment)));
        let mut href = rest.split('?').next().unwrap_or(rest).to_owned();
        if let Some(fragment) = fragment {
            href.push('#');
            href.push_str(fragment);
        }
        return js::decode_uri(&href).unwrap_or_else(|| url.to_owned());
    }
    let mut chars = input.chars();
    if matches!((chars.next(), chars.next()), (Some('/' | '\\'), Some('/' | '\\'))) {
        // Scheme-relative: another host on the fake origin's scheme.
        let rest = &input[2..];
        let host_end = rest.find(['/', '\\', '?', '#']).unwrap_or(rest.len());
        // Hosts the URL parser rejects (`resolveURL` then returns `url`):
        // empty, or holding a forbidden domain code point once
        // percent-decoded. Non-ASCII hosts (which it would punycode) and
        // credentials are not handled and also return `url`.
        let host = js::decode_uri_component(&rest[..host_end]).unwrap_or_else(|| rest[..host_end].to_owned());
        let forbidden = |c: char| {
            c <= ' ' || c >= '\u{7F}' || matches!(c, '#' | '/' | ':' | '<' | '>' | '?' | '@' | '[' | '\\' | ']' | '^' | '|' | '%')
        };
        if host.is_empty() || host.contains(forbidden) {
            return url.to_owned();
        }
        let (path, _, fragment) = split(&rest[host_end..]);
        let mut segments = Vec::new();
        push_segments(&mut segments, path.get(1..).unwrap_or(""));
        let mut href = format!("https://{}/{}", rest[..host_end].to_lowercase(), segments.join("/"));
        if let Some(fragment) = fragment {
            href.push('#');
            href.push_str(fragment);
        }
        return js::decode_uri(&href).unwrap_or_else(|| url.to_owned());
    }
    let base = clean(relative_to);
    let (base_path, _, _) = split(&base);
    let mut base_segments = Vec::new();
    push_segments(&mut base_segments, base_path);
    let (path, _, fragment) = split(&input);
    let mut segments;
    if path.starts_with(['/', '\\']) {
        segments = Vec::new();
        push_segments(&mut segments, &path[1..]);
    } else if path.is_empty() {
        // `?query` and `#fragment` keep the base path.
        segments = base_segments;
    } else {
        segments = base_segments;
        segments.pop();
        push_segments(&mut segments, path);
    }
    // The query is cleared (`obj.search = ''`); the fragment stays.
    let mut href = segments.join("/");
    if let Some(fragment) = fragment {
        href.push('#');
        href.push_str(fragment);
    }
    js::decode_uri(&href).unwrap_or_else(|| url.to_owned())
}

#[cfg(test)]
mod tests {
    use super::resolve_url;

    #[test]
    fn resolves_against_the_base_directory() {
        assert_eq!(resolve_url("chapter1.xhtml", "OEBPS/content.opf"), "OEBPS/chapter1.xhtml");
        assert_eq!(resolve_url("../Images/a b.png", "OEBPS/Text/c.xhtml"), "OEBPS/Images/a b.png");
        assert_eq!(resolve_url("Text/c%20d.xhtml#p1", "OEBPS/content.opf"), "OEBPS/Text/c d.xhtml#p1");
        assert_eq!(resolve_url("/x.xhtml?q=1", "OEBPS/content.opf"), "x.xhtml");
        assert_eq!(resolve_url("../../../x.xhtml", "content.opf"), "x.xhtml");
        assert_eq!(resolve_url("#frag", "OEBPS/nav.xhtml"), "OEBPS/nav.xhtml#frag");
        assert_eq!(resolve_url("a%2Fb.xhtml", "content.opf"), "a%2Fb.xhtml");
        assert_eq!(resolve_url("bad%zz.xhtml", "OEBPS/content.opf"), "bad%zz.xhtml");
        assert_eq!(resolve_url("dir/.", "OEBPS/content.opf"), "OEBPS/dir/");
        assert_eq!(resolve_url("Text\\c.xhtml", "OEBPS/content.opf"), "OEBPS/Text/c.xhtml");
        assert_eq!(resolve_url("%2e%2e/x.xhtml", "OEBPS/Text/content.opf"), "OEBPS/x.xhtml");
        assert_eq!(resolve_url("http://example.com/a?b#c", "content.opf"), "http://example.com/a#c");
    }
}

#[cfg(test)]
mod golden {
    use super::resolve_url;

    /// tests/data/url-golden.json: `resolveURL` run by Node over generated
    /// paths (tests/data/url-golden.mjs).
    #[test]
    fn matches_resolve_url() {
        let cases: Vec<(String, String, String)> = serde_json::from_str(include_str!("../tests/data/url-golden.json")).unwrap();
        let mut failures = Vec::new();
        for (url, base, expected) in &cases {
            let actual = resolve_url(url, base);
            if &actual != expected {
                failures.push(format!("{url:?} against {base:?}: {actual:?}, expected {expected:?}"));
            }
        }
        assert!(failures.is_empty(), "{} of {} differ:\n{}", failures.len(), cases.len(), failures[..failures.len().min(30)].join("\n"));
    }
}
