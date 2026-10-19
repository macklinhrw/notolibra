//! JavaScript string semantics the ports rely on.

use markdown::NodeKind;

/// JavaScript's `\s` (and the characters `String.prototype.trim` removes):
/// WhiteSpace plus LineTerminator. Unlike `char::is_whitespace` it includes
/// U+FEFF and excludes U+0085.
pub(crate) fn is_js_space(c: char) -> bool {
    const SPACES: &[char] = &[
        '\t', '\n', '\u{0B}', '\u{0C}', '\r', ' ', '\u{A0}', '\u{1680}', '\u{2028}', '\u{2029}',
        '\u{202F}', '\u{205F}', '\u{3000}', '\u{FEFF}',
    ];
    SPACES.contains(&c) || ('\u{2000}'..='\u{200A}').contains(&c)
}

/// JavaScript's multiline line terminators (where `^` and `$` match with `m`).
pub(crate) fn is_js_line_terminator(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// `String.prototype.trim`.
pub(crate) fn js_trim(s: &str) -> &str {
    s.trim_matches(is_js_space)
}

pub(crate) fn js_trim_start(s: &str) -> &str {
    s.trim_start_matches(is_js_space)
}

pub(crate) fn js_trim_end(s: &str) -> &str {
    s.trim_end_matches(is_js_space)
}

/// `text.lastIndexOf('\n', pos - 1) + 1`: the start of the line containing
/// `pos`. (At `pos == 0` JavaScript clamps the search to index 0, which can
/// return 1 when the text starts with a newline; every caller slices
/// `lineStart..pos`, which is empty either way, so this returns 0.)
pub(crate) fn line_start(text: &str, pos: usize) -> usize {
    text[..pos].rfind('\n').map_or(0, |i| i + 1)
}

/// CodeMirror's `doc.lineAt(pos).to`: the next `\n` at or after `pos`, or
/// the end of the text.
pub(crate) fn line_end(text: &str, pos: usize) -> usize {
    text[pos..].find('\n').map_or(text.len(), |i| pos + i)
}

/// The UTF-16 length, for limits the TypeScript states in UTF-16 units.
pub(crate) fn utf16_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// `/^(?:ATXHeading|SetextHeading)([1-6])$/`: a heading's level, or 0.
pub(crate) fn heading_level(kind: NodeKind) -> u8 {
    match kind {
        NodeKind::ATXHeading1 | NodeKind::SetextHeading1 => 1,
        NodeKind::ATXHeading2 | NodeKind::SetextHeading2 => 2,
        NodeKind::ATXHeading3 => 3,
        NodeKind::ATXHeading4 => 4,
        NodeKind::ATXHeading5 => 5,
        NodeKind::ATXHeading6 => 6,
        _ => 0,
    }
}

/// `source.replace(/^#+\s*|\n[=-]+\s*$/g, '').trim()`: a heading's label.
/// Closing ATX hashes (`# A ##`) stay in the label, as in the TypeScript.
pub(crate) fn heading_label(source: &str) -> String {
    let mut rest = source;
    // `^#+\s*`, only at the very start (no `m` flag).
    if rest.starts_with('#') {
        rest = rest.trim_start_matches('#');
        rest = js_trim_start(rest);
    }
    // `\n[=-]+\s*$`: the leftmost newline followed by `=`/`-` and then only
    // whitespace up to the end. Searched after the first alternative's match.
    let mut cut = None;
    for (i, _) in rest.match_indices('\n') {
        let tail = &rest[i + 1..];
        let marks = tail.len() - tail.trim_start_matches(['=', '-']).len();
        if marks > 0 && js_trim_start(&tail[marks..]).is_empty() {
            cut = Some(i);
            break;
        }
    }
    js_trim(cut.map_or(rest, |i| &rest[..i])).to_string()
}

/// `encodeURIComponent` for one character.
pub(crate) fn encode_uri_char(c: char, out: &mut String) {
    let mut buf = [0u8; 4];
    for byte in c.encode_utf8(&mut buf).bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
}

/// The start of the character before `pos` (`pos` must be > 0).
pub(crate) fn prev_char_start(text: &str, pos: usize) -> usize {
    text[..pos].char_indices().next_back().map_or(0, |(i, _)| i)
}
