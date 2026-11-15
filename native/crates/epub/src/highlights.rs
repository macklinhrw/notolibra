//! Highlight and bookmark links: `src/epub/highlights.ts`.
//!
//! A highlight link is `[[path#cfi=epubcfi(…)&color=name|Chapter]]` and a
//! bookmark link `[[path#bookmark=epubcfi(…)|Chapter]]`; brackets, pipes
//! and escapes in the CFI stay percent-encoded so the wiki link stays intact.

use crate::js;

/// One palette for every reader: the user's PDF++ colours, keyed by name in links.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum HighlightColor {
    #[default]
    Yellow,
    Red,
    Note,
    Important,
}

/// `highlightColors`: id, label and fill. The fills are `pdfColors` in
/// `src/pdf/preferences.ts`.
pub const HIGHLIGHT_COLORS: [(HighlightColor, &str, &str, &str); 4] = [
    (HighlightColor::Yellow, "yellow", "Yellow", "#ffd000"),
    (HighlightColor::Red, "red", "Red", "#ea5252"),
    (HighlightColor::Note, "note", "Note", "#086ddd"),
    (HighlightColor::Important, "important", "Important", "#bb61e5"),
];

/// `defaultHighlightColor`.
pub const DEFAULT_HIGHLIGHT_COLOR: HighlightColor = HighlightColor::Yellow;

impl HighlightColor {
    pub const ALL: [HighlightColor; 4] = [HighlightColor::Yellow, HighlightColor::Red, HighlightColor::Note, HighlightColor::Important];

    fn entry(self) -> &'static (HighlightColor, &'static str, &'static str, &'static str) {
        HIGHLIGHT_COLORS.iter().find(|entry| entry.0 == self).unwrap_or(&HIGHLIGHT_COLORS[0])
    }

    /// The name links use.
    pub fn id(self) -> &'static str {
        self.entry().1
    }

    pub fn label(self) -> &'static str {
        self.entry().2
    }

    /// `highlightFill(color)`: the CSS colour.
    pub fn fill(self) -> &'static str {
        self.entry().3
    }

    /// `highlightColor(value)`: a name, case-insensitively; yellow otherwise.
    pub fn parse(value: &str) -> HighlightColor {
        let lower = value.to_lowercase();
        HighlightColor::ALL.into_iter().find(|color| color.id() == lower).unwrap_or(DEFAULT_HIGHLIGHT_COLOR)
    }
}

/// `highlightFill(color)` for a colour name; yellow's for unknown names.
pub fn highlight_fill(color: &str) -> &'static str {
    HighlightColor::ALL.into_iter().find(|c| c.id() == color).unwrap_or(HighlightColor::Yellow).fill()
}

/// `HighlightLocation`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HighlightLocation {
    pub cfi: String,
    pub color: HighlightColor,
}

/// `encodeCfi`: `encodeURIComponent` with `/ ! , :` kept readable.
fn encode_cfi(cfi: &str) -> String {
    js::encode_uri_component(cfi).replace("%2F", "/").replace("%21", "!").replace("%2C", ",").replace("%3A", ":")
}

/// `highlightFragment`: `cfi=…&color=…`.
pub fn highlight_fragment(location: &HighlightLocation) -> String {
    format!("cfi={}&color={}", encode_cfi(&location.cfi), location.color.id())
}

/// `/(?:^|&)name=/`.
fn has_param(fragment: &str, name: &str) -> bool {
    let key = format!("{name}=");
    fragment.starts_with(&key) || fragment.contains(&format!("&{key}"))
}

/// `/^epubcfi\(.+\)$/`: something inside, no line terminators.
fn is_wrapped_cfi(value: &str) -> bool {
    crate::cfi::is_cfi(value) && value.len() > 9
}

/// `parseHighlightFragment`: `cfi=epubcfi(…)&color=…`, raw or already
/// decoded once.
pub fn parse_highlight_fragment(fragment: &str) -> Option<HighlightLocation> {
    let fragment = fragment.strip_prefix('#').unwrap_or(fragment);
    if !has_param(fragment, "cfi") {
        return None;
    }
    let cfi = js::trim(&js::search_param(fragment, "cfi")?).to_owned();
    if cfi.is_empty() || !is_wrapped_cfi(&cfi) {
        return None;
    }
    let color = HighlightColor::parse(js::search_param(fragment, "color").as_deref().unwrap_or(""));
    Some(HighlightLocation { cfi, color })
}

/// `bookmarkFragment`: `bookmark=…`.
pub fn bookmark_fragment(cfi: &str) -> String {
    format!("bookmark={}", encode_cfi(cfi))
}

/// `parseBookmarkFragment`: the CFI of `bookmark=epubcfi(…)`.
pub fn parse_bookmark_fragment(fragment: &str) -> Option<String> {
    let fragment = fragment.strip_prefix('#').unwrap_or(fragment);
    if !has_param(fragment, "bookmark") {
        return None;
    }
    let cfi = js::trim(&js::search_param(fragment, "bookmark")?).to_owned();
    (!cfi.is_empty() && is_wrapped_cfi(&cfi)).then_some(cfi)
}

/// `readerDestination`: a highlight's or bookmark's CFI, or a book-internal
/// href (decoded when it can be).
pub fn reader_destination(fragment: &str) -> String {
    if let Some(location) = parse_highlight_fragment(fragment) {
        return location.cfi;
    }
    if let Some(cfi) = parse_bookmark_fragment(fragment) {
        return cfi;
    }
    js::decode_uri_component(fragment).unwrap_or_else(|| fragment.to_owned())
}

/// `wikiTarget`: `% [ ] | # ^` percent-encoded.
fn wiki_target(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        match c {
            '%' | '[' | ']' | '|' | '#' | '^' => out.push_str(&js::encode_uri_component(&c.to_string())),
            c => out.push(c),
        }
    }
    out
}

/// `wikiLabel`: brackets, pipes and line breaks as spaces, collapsed.
fn wiki_label(label: &str) -> String {
    let spaced: String = label.chars().map(|c| if matches!(c, '[' | ']' | '|' | '\r' | '\n') { ' ' } else { c }).collect();
    js::trim(&js::collapse_spaces(&spaced)).to_owned()
}

fn with_label(target: String, label: &str) -> String {
    let label = wiki_label(label);
    if label.is_empty() { format!("[[{target}]]") } else { format!("[[{target}|{label}]]") }
}

/// `bookLink(path)`.
pub fn book_link(path: &str) -> String {
    format!("[[{}]]", wiki_target(path))
}

/// `highlightLink(path, location, label)`.
pub fn highlight_link(path: &str, location: &HighlightLocation, label: &str) -> String {
    with_label(format!("{}#{}", wiki_target(path), highlight_fragment(location)), label)
}

/// `bookmarkLink(path, cfi, label)`.
pub fn bookmark_link(path: &str, cfi: &str, label: &str) -> String {
    with_label(format!("{}#{}", wiki_target(path), bookmark_fragment(cfi)), label)
}

/// `quoteWithLink`: a portable quote for pasting elsewhere.
pub fn quote_with_link(path: &str, location: &HighlightLocation, text: &str, label: &str) -> String {
    // `.split(/\r?\n+/)`
    let normalized = js::trim(text);
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut chars = normalized.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\n' || (c == '\r' && chars.peek() == Some(&'\n')) {
            if c == '\r' {
                chars.next();
            }
            while chars.peek() == Some(&'\n') {
                chars.next();
            }
            lines.push(std::mem::take(&mut current));
        } else {
            current.push(c);
        }
    }
    lines.push(current);
    let quote = lines.iter().map(|line| format!("> {}", js::trim(line))).collect::<Vec<_>>().join("\n");
    format!("{quote}\n\n{}", highlight_link(path, location, label))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOOK: &str = "Books/Letters from a Stoic.epub";

    /// tests/epub-book-note.test.ts, "highlight links".
    #[test]
    fn round_trips_cfis_that_contain_brackets_escapes_and_commas() {
        let cfi = "epubcfi(/6/4[chap01ref]!/4[body01]/10[para05],/2/1:1,/3:4)";
        let location = HighlightLocation { cfi: cfi.into(), color: HighlightColor::Important };
        let link = highlight_link(BOOK, &location, "Chapter [1] | intro");
        assert_eq!(
            link,
            "[[Books/Letters from a Stoic.epub#cfi=epubcfi(/6/4%5Bchap01ref%5D!/4%5Bbody01%5D/10%5Bpara05%5D,/2/1:1,/3:4)&color=important|Chapter 1 intro]]"
        );
        let fragment = &link[link.find('#').unwrap() + 1..link.find('|').unwrap()];
        assert_eq!(parse_highlight_fragment(fragment), Some(location.clone()));
        assert_eq!(parse_highlight_fragment(&js::decode_uri_component(fragment).unwrap()), Some(location));
        assert_eq!(reader_destination(fragment), cfi);
        assert_eq!(reader_destination("chapter%201.xhtml"), "chapter 1.xhtml");
        assert_eq!(parse_highlight_fragment("page=3"), None);
    }

    /// tests/epub-book-note.test.ts, "links bookmarks to the page they mark".
    #[test]
    fn links_bookmarks_to_the_page_they_mark() {
        let cfi = "epubcfi(/6/4[chap01ref]!/4[body01]/10[para05]/2/1:3)";
        let link = bookmark_link(BOOK, cfi, "Letter [2]");
        assert_eq!(
            link,
            "[[Books/Letters from a Stoic.epub#bookmark=epubcfi(/6/4%5Bchap01ref%5D!/4%5Bbody01%5D/10%5Bpara05%5D/2/1:3)|Letter 2]]"
        );
        let fragment = &link[link.find('#').unwrap() + 1..link.find('|').unwrap()];
        assert_eq!(parse_bookmark_fragment(fragment).as_deref(), Some(cfi));
        assert_eq!(parse_highlight_fragment(fragment), None);
        assert_eq!(reader_destination(fragment), cfi);
    }

    #[test]
    fn colours_and_quotes() {
        assert_eq!(HighlightColor::parse("RED"), HighlightColor::Red);
        assert_eq!(HighlightColor::parse("teal"), HighlightColor::Yellow);
        assert_eq!(highlight_fill("note"), "#086ddd");
        assert_eq!(highlight_fill("x"), "#ffd000");
        let location = HighlightLocation { cfi: "epubcfi(/6/2!/4/2/1:0)".into(), color: HighlightColor::Yellow };
        assert_eq!(
            quote_with_link("a.epub", &location, " One \r\n\n two ", ""),
            "> One\n> two\n\n[[a.epub#cfi=epubcfi(/6/2!/4/2/1:0)&color=yellow]]"
        );
        assert_eq!(book_link("a#b^c%.epub"), "[[a%23b%5Ec%25.epub]]");
        assert_eq!(parse_highlight_fragment("#cfi=epubcfi()"), None);
        assert_eq!(parse_highlight_fragment("x=1&cfi=epubcfi(/2)&color=Note").map(|l| l.color), Some(HighlightColor::Note));
    }
}
