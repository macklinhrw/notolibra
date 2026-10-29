//! A terminal's scrollback and screen as bytes a new terminal can replay
//! (VS Code's revived terminals, which replay xterm's `SerializeAddon`
//! output above a new shell): Ghostty's VT formatter
//! (`ghostty_formatter_*`), so each row keeps its colours, styles and
//! hyperlinks as escapes, and wrapped rows are joined to wrap again at the
//! new width.

use crate::ffi::FORMAT_VT;
use crate::vt::Vt;

/// Every line, scrollback first, as replayable bytes: lines end in CR LF,
/// trailing blank lines dropped, the last line ending without a newline,
/// and no style left set.
pub(crate) fn serialize(vt: &Vt) -> String {
    let formatted = vt.format(FORMAT_VT);
    let mut lines: Vec<&str> = formatted.split('\n').map(|line| line.strip_suffix('\r').unwrap_or(line)).collect();
    // A line of escapes alone (a style reset) shows nothing.
    let blank = |line: &str| strip_escapes(line).trim().is_empty();
    while lines.last().is_some_and(|line| blank(line)) {
        lines.pop();
    }
    let mut out = lines.join("\r\n");
    if !out.is_empty() {
        // A colour left set by the last line mustn't reach the new shell.
        out.push_str("\x1b[0m");
    }
    out
}

/// The text of a line without its escape sequences (CSI and OSC).
fn strip_escapes(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('[') => {
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\x07' || c == '\x1b' && chars.next_if_eq(&'\\').is_some() {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}
