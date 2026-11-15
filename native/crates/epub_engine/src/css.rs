//! Book stylesheets, rewritten as the Electron reader's are, and the CSS
//! properties Stylo's Servo build doesn't parse, carried to the reader.
//!
//! - [`foliate`] is the paginator's rewrite of every CSS file it loads
//!   (`paginator.js`, `open`): `-epub-` prefixes dropped, `page-break-*`
//!   turned into `-webkit-column-break-*` and `break-*: page` into
//!   `column`, so books' page breaks become column breaks. Like Electron, it
//!   isn't applied to `<style>` elements or `style` attributes.
//! - [`capture`] copies `hyphens` and the break properties into custom
//!   properties (`--sb-hyphens`, `--sb-break-before`, `--sb-break-after`)
//!   placed just before each declaration, with its `!important`, so the
//!   cascade picks the same winner for them as for the real property. Break
//!   values are reduced to what Chromium does with them in columns:
//!   `column` forces a break (`break-*: column`,
//!   `-webkit-column-break-*: always`); anything else doesn't (`page`,
//!   `left`, `always` from `page-break-*`: page breaks don't apply in
//!   columns). The before stylesheet resets the break properties on every
//!   element ([`BREAK_RESET`]), as they don't inherit. `text-wrap-style`
//!   (and the `text-wrap` shorthand) becomes `--sb-text-wrap`.

use std::borrow::Cow;

/// Every element starts with no forced break (the break properties don't
/// inherit, custom properties do).
pub const BREAK_RESET: &str = "* { --sb-break-before: auto; --sb-break-after: auto; }\n";

/// `paginator.js`'s CSS transform (without the `vw`/`vh` replacement).
pub fn foliate(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let bytes = css.as_bytes();
    let mut index = 0;
    while index < css.len() {
        let rest = &css[index..];
        let previous = index.checked_sub(1).map(|at| bytes[at]);
        // `(?<=[{\s;])-epub-` → ``
        if previous.is_some_and(|b| b == b'{' || b == b';' || b.is_ascii_whitespace()) && starts_with_ignore_case(rest, "-epub-") {
            index += "-epub-".len();
            continue;
        }
        // `page-break-(after|before|inside)\s*:` → `-webkit-column-break-$1:`
        if starts_with_ignore_case(rest, "page-break-") {
            let after = &rest["page-break-".len()..];
            if let Some(side) = ["after", "before", "inside"].into_iter().find(|side| starts_with_ignore_case(after, side)) {
                let tail = &after[side.len()..];
                let spaces = tail.len() - tail.trim_start().len();
                if tail[spaces..].starts_with(':') {
                    out.push_str("-webkit-column-break-");
                    out.push_str(&after[..side.len()]);
                    out.push(':');
                    index += "page-break-".len() + side.len() + spaces + 1;
                    continue;
                }
            }
        }
        // `break-(after|before|inside)\s*:\s*(avoid-)?page` → `break-$1: $2column`
        if starts_with_ignore_case(rest, "break-") && !previous.is_some_and(|b| b == b'-' || b.is_ascii_alphanumeric()) {
            let after = &rest["break-".len()..];
            if let Some(side) = ["after", "before", "inside"].into_iter().find(|side| starts_with_ignore_case(after, side)) {
                let tail = &after[side.len()..];
                let spaces = tail.len() - tail.trim_start().len();
                if let Some(value) = tail[spaces..].strip_prefix(':') {
                    let gap = value.len() - value.trim_start().len();
                    let value = &value[gap..];
                    let avoid = starts_with_ignore_case(value, "avoid-");
                    let word = if avoid { &value["avoid-".len()..] } else { value };
                    if starts_with_ignore_case(word, "page") {
                        out.push_str("break-");
                        out.push_str(&after[..side.len()]);
                        out.push_str(": ");
                        if avoid {
                            out.push_str(&value[.."avoid-".len()]);
                        }
                        out.push_str("column");
                        index += "break-".len() + side.len() + spaces + 1 + gap + if avoid { "avoid-".len() } else { 0 } + "page".len();
                        continue;
                    }
                }
            }
        }
        let c = rest.chars().next().unwrap();
        out.push(c);
        index += c.len_utf8();
    }
    out
}

fn starts_with_ignore_case(text: &str, prefix: &str) -> bool {
    text.len() >= prefix.len() && text.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

/// What a captured declaration becomes.
fn captured(name: &str, value: &str) -> Option<(&'static str, &'static str)> {
    let name = name.to_ascii_lowercase();
    let value = value.trim().to_ascii_lowercase();
    let word = value.split_whitespace().next().unwrap_or("");
    let side = |name: &str| if name.ends_with("before") { "--sb-break-before" } else { "--sb-break-after" };
    match name.as_str() {
        "hyphens" | "-webkit-hyphens" => Some((
            "--sb-hyphens",
            match word {
                "auto" => "auto",
                "none" => "none",
                _ => "manual",
            },
        )),
        "break-before" | "break-after" => Some((side(&name), if word == "column" { "column" } else { "auto" })),
        "-webkit-column-break-before" | "-webkit-column-break-after" => {
            Some((side(&name), if word == "always" { "column" } else { "auto" }))
        }
        "page-break-before" | "page-break-after" => Some((side(&name), "auto")),
        // `text-wrap` (the shorthand) and `text-wrap-style`: only the style.
        "text-wrap" | "text-wrap-style" => Some((
            "--sb-text-wrap",
            if value.contains("pretty") {
                "pretty"
            } else if value.contains("balance") {
                "balance"
            } else {
                "auto"
            },
        )),
        _ => None,
    }
}

const NAMES: [&str; 4] = ["hyphens", "break-", "column-break-", "text-wrap"];

/// Adds the custom properties before each captured declaration. Works on
/// whole stylesheets and on `style` attributes' declaration lists.
pub fn capture(css: &str) -> Cow<'_, str> {
    let lower_has = |needle: &str| css.as_bytes().windows(needle.len()).any(|window| window.eq_ignore_ascii_case(needle.as_bytes()));
    if !NAMES.iter().any(|name| lower_has(name)) {
        return Cow::Borrowed(css);
    }
    let bytes = css.as_bytes();
    let mut out = String::with_capacity(css.len() + 64);
    let mut index = 0;
    // Whether the scanner is where a declaration (or a selector) may begin.
    let mut at_start = true;
    while index < bytes.len() {
        let b = bytes[index];
        match b {
            b'/' if bytes.get(index + 1) == Some(&b'*') => {
                let end = css[index + 2..].find("*/").map_or(css.len(), |at| index + 2 + at + 2);
                out.push_str(&css[index..end]);
                index = end;
                continue;
            }
            b'"' | b'\'' => {
                let end = string_end(bytes, index);
                out.push_str(&css[index..end]);
                index = end;
                at_start = false;
                continue;
            }
            b'{' | b';' | b'}' => {
                out.push(b as char);
                index += 1;
                at_start = true;
                continue;
            }
            _ if b.is_ascii_whitespace() => {
                out.push(b as char);
                index += 1;
                continue;
            }
            _ => {}
        }
        if at_start && (b == b'-' || b.is_ascii_alphabetic()) {
            let name_end = index + bytes[index..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == b'-' || **c == b'_').count();
            let name = &css[index..name_end];
            let colon = name_end + bytes[name_end..].iter().take_while(|c| c.is_ascii_whitespace()).count();
            if bytes.get(colon) == Some(&b':') {
                let value_end = value_end(bytes, colon + 1);
                let value = &css[colon + 1..value_end];
                if let Some((property, normalized)) = captured(name, value) {
                    let important = value.to_ascii_lowercase().contains("!important");
                    out.push_str(property);
                    out.push_str(": ");
                    out.push_str(normalized);
                    if important {
                        out.push_str(" !important");
                    }
                    out.push_str("; ");
                }
                out.push_str(&css[index..value_end]);
                index = value_end;
                at_start = false;
                continue;
            }
        }
        at_start = false;
        let c = css[index..].chars().next().unwrap();
        out.push(c);
        index += c.len_utf8();
    }
    Cow::Owned(out)
}

fn string_end(bytes: &[u8], start: usize) -> usize {
    let quote = bytes[start];
    let mut index = start + 1;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' => index += 2,
            b if b == quote => return index + 1,
            b'\n' => return index,
            _ => index += 1,
        }
    }
    bytes.len()
}

/// The end of a declaration's value: the `;` or `}` outside strings and
/// brackets.
fn value_end(bytes: &[u8], start: usize) -> usize {
    let mut depth = 0usize;
    let mut index = start;
    while index < bytes.len() {
        match bytes[index] {
            b'"' | b'\'' => {
                index = string_end(bytes, index);
                continue;
            }
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b';' | b'}' if depth == 0 => return index,
            b'{' if depth == 0 => return index,
            _ => {}
        }
        index += 1;
    }
    bytes.len()
}

/// Rewrites the contents of every `<style>` element in an HTML source
/// with [`capture`]. (`<style>` is raw text: it ends at the first
/// `</style`.)
pub fn capture_style_elements(html: &str) -> Cow<'_, str> {
    let lower = html.to_ascii_lowercase();
    if !lower.contains("<style") || !NAMES.iter().any(|name| lower.contains(name)) {
        return Cow::Borrowed(html);
    }
    let mut out = String::with_capacity(html.len() + 64);
    let mut at = 0;
    let mut search = 0;
    while let Some(found) = lower[search..].find("<style") {
        let open = search + found;
        let after_name = open + "<style".len();
        if !lower[after_name..].starts_with(|c: char| c == '>' || c == '/' || c.is_ascii_whitespace()) {
            search = after_name;
            continue;
        }
        let Some(close_start) = lower[after_name..].find('>').map(|at| after_name + at + 1) else { break };
        let end = lower[close_start..].find("</style").map_or(html.len(), |at| close_start + at);
        out.push_str(&html[at..close_start]);
        out.push_str(&capture(&html[close_start..end]));
        at = end;
        search = end;
    }
    out.push_str(&html[at..]);
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foliate_rewrites_page_breaks_as_column_breaks() {
        assert_eq!(
            foliate("h1 { page-break-before: always; -epub-hyphens: auto }"),
            "h1 { -webkit-column-break-before: always; hyphens: auto }"
        );
        assert_eq!(foliate("p{break-after:avoid-page}"), "p{break-after: avoid-column}");
        assert_eq!(foliate(".x { break-inside :page; }"), ".x { break-inside: column; }");
        // Not inside other names.
        assert_eq!(foliate("a { line-break-x: page }"), "a { line-break-x: page }");
    }

    #[test]
    fn captures_hyphens_and_breaks() {
        assert_eq!(capture("p { hyphens: auto; color: red }"), "p { --sb-hyphens: auto; hyphens: auto; color: red }");
        assert_eq!(capture("p{-webkit-hyphens:none !important}"), "p{--sb-hyphens: none !important; -webkit-hyphens:none !important}");
        assert_eq!(
            capture("h2 { -webkit-column-break-before: always }"),
            "h2 { --sb-break-before: column; -webkit-column-break-before: always }"
        );
        assert_eq!(capture("h2 { page-break-after: always }"), "h2 { --sb-break-after: auto; page-break-after: always }");
        assert_eq!(capture("break-before: column"), "--sb-break-before: column; break-before: column");
        assert_eq!(capture("p { text-wrap: pretty; }"), "p { --sb-text-wrap: pretty; text-wrap: pretty; }");
        // Selectors, strings and comments are left alone.
        assert_eq!(
            capture("a[title='hyphens: auto'] { color: red } /* hyphens: auto */"),
            "a[title='hyphens: auto'] { color: red } /* hyphens: auto */"
        );
        assert!(matches!(capture("p { color: red }"), Cow::Borrowed(_)));
    }

    #[test]
    fn rewrites_style_elements_only() {
        let html =
            "<p style=\"x\">hyphens: auto</p><style type=\"text/css\">p { hyphens: auto }</style><STYLE>h1{break-before:column}</STYLE>";
        assert_eq!(
            capture_style_elements(html),
            "<p style=\"x\">hyphens: auto</p><style type=\"text/css\">p { --sb-hyphens: auto; hyphens: auto }</style><STYLE>h1{--sb-break-before: column; break-before:column}</STYLE>"
        );
    }
}
