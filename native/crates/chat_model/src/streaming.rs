//! A streaming reply shown a block at a time, as T3 Code shows it by default
//! (`responseStreamingMode: "paragraph"`, "Show finished paragraphs";
//! `apps/server/src/orchestration-v2/assistantStreaming.ts` at `1c8e79e`).
//! A port of its `splitBufferedAssistantText`: only fully terminated lines
//! count, so a partial line never shows; a block ends at a blank line, a
//! closed code fence, the start of a list item (tight lists arrive item by
//! item) or an unindented heading; a section title (a heading, or a line in
//! bold) waits until a content line follows it.

/// The least time between two releases of a reply's text (T3's 400 ms).
pub const RELEASE_INTERVAL_MS: u64 = 400;

/// The byte length of `text`'s finished blocks: the part that can be shown
/// while the reply is still being written (T3's `ready`).
pub fn ready_len(text: &str) -> usize {
    let mut open_fence: Option<(u8, usize, usize)> = None; // (marker char, marker length, indent)
    let mut boundary: Option<usize> = None;
    let mut line_start = 0;
    let mut title_awaiting_content = false;
    loop {
        let newline = text[line_start..].find('\n').map(|n| line_start + n);
        let line = text[line_start..newline.unwrap_or(text.len())].trim_end_matches([' ', '\t', '\r']);
        if open_fence.is_none() && line_start > 0 && !title_awaiting_content && list_item_start(line) {
            boundary = Some(line_start);
        }
        let Some(newline) = newline else { break };
        if let Some((marker, length, indent)) = fence(line) {
            match open_fence {
                None => {
                    open_fence = Some((marker, length, indent));
                    title_awaiting_content = false;
                }
                // CommonMark: a closing fence carries no info string.
                Some((open, open_length, open_indent))
                    if marker == open && length >= open_length && indent <= open_indent + 3 && line.len() == indent + length =>
                {
                    open_fence = None;
                    boundary = Some(newline + 1);
                }
                Some(_) => {}
            }
        } else if open_fence.is_none() && blank(line) && line_start > 0 {
            if !title_awaiting_content {
                boundary = Some(newline + 1);
            }
        } else if open_fence.is_none() {
            if line_start > 0 && !title_awaiting_content && top_level_heading(line) {
                boundary = Some(line_start);
            }
            title_awaiting_content = section_title(line);
        }
        line_start = newline + 1;
    }
    boundary.unwrap_or(0)
}

/// `^( *)(`{3,}|~{3,})`: an opening fence may sit at any indentation.
fn fence(line: &str) -> Option<(u8, usize, usize)> {
    let bytes = line.as_bytes();
    let indent = bytes.iter().take_while(|&&b| b == b' ').count();
    let marker = *bytes.get(indent)?;
    if marker != b'`' && marker != b'~' {
        return None;
    }
    let length = bytes[indent..].iter().take_while(|&&b| b == marker).count();
    (length >= 3).then_some((marker, length, indent))
}

/// CommonMark blank lines hold only spaces and tabs.
fn blank(line: &str) -> bool {
    line.bytes().all(|b| b == b' ' || b == b'\t')
}

/// `^[ \t]*(?:[-*+]|\d{1,9}[.)])[ \t]`: the trailing space is required, so a
/// partial `-` or `1.` never matches before the marker is finished.
fn list_item_start(line: &str) -> bool {
    let rest = line.trim_start_matches([' ', '\t']).as_bytes();
    let after = match rest.first() {
        Some(b'-' | b'*' | b'+') => 1,
        Some(b'0'..=b'9') => {
            let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
            if digits > 9 || !matches!(rest.get(digits), Some(b'.' | b')')) {
                return false;
            }
            digits + 1
        }
        _ => return false,
    };
    matches!(rest.get(after), Some(b' ' | b'\t'))
}

/// `#{1,6}` followed by a space, a tab or the line's end.
fn atx(line: &str) -> bool {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    (1..=6).contains(&hashes) && matches!(line.as_bytes().get(hashes), None | Some(b' ' | b'\t'))
}

/// An unindented heading ends the paragraph or list above it.
fn top_level_heading(line: &str) -> bool {
    atx(line)
}

/// `^ {0,3}(?:#{1,6}(?:[ \t]|$)|\*\*(?:[^*]|\*(?!\*))+\*\*:?$)`: a heading,
/// or a line that is all bold (with an optional colon).
fn section_title(line: &str) -> bool {
    let indent = line.bytes().take_while(|&b| b == b' ').count();
    if indent > 3 {
        return false;
    }
    let line = &line[indent..];
    if atx(line) {
        return true;
    }
    let Some(inner) = line.strip_prefix("**") else { return false };
    let inner = inner.strip_suffix(':').unwrap_or(inner);
    let Some(inner) = inner.strip_suffix("**") else { return false };
    !inner.is_empty() && !inner.contains("**")
}

#[cfg(test)]
mod tests {
    use super::ready_len;

    fn split(text: &str) -> (&str, &str) {
        text.split_at(ready_len(text))
    }

    // T3's `assistantStreaming.test.ts`.
    #[test]
    fn keeps_code_fences_intact() {
        assert_eq!(split("Intro\n\n```ts\nx()\n\n"), ("Intro\n\n", "```ts\nx()\n\n"));
        assert_eq!(split("```ts\nx()\n```\nrest"), ("```ts\nx()\n```\n", "rest"));
    }

    #[test]
    fn holds_a_section_heading_until_its_content_has_a_boundary() {
        assert_eq!(split("Intro\n\n## Results\n\n"), ("Intro\n\n", "## Results\n\n"));
        assert_eq!(split("**Results**\n\nBody\n\nNext"), ("**Results**\n\nBody\n\n", "Next"));
    }

    // The rest of its behaviour, as its comments describe it.
    #[test]
    fn a_partial_line_never_shows() {
        assert_eq!(split("Half a sente"), ("", "Half a sente"));
        assert_eq!(split("One paragraph.\nstill going"), ("", "One paragraph.\nstill going"));
        assert_eq!(split("Done.\n\nNext is half"), ("Done.\n\n", "Next is half"));
    }

    #[test]
    fn a_tight_list_arrives_item_by_item() {
        assert_eq!(split("Steps:\n\n- one\n- two\n- thr"), ("Steps:\n\n- one\n- two\n", "- thr"));
        // A marker without its space yet isn't an item.
        assert_eq!(split("- one\n-"), ("", "- one\n-"));
        assert_eq!(split("1. a\n2. b"), ("1. a\n", "2. b"));
    }

    #[test]
    fn an_unindented_heading_ends_the_block_above_it() {
        assert_eq!(split("Para\n# Title\nBody\n"), ("Para\n", "# Title\nBody\n"));
        // Inside a fence nothing ends a block; a fence with an info string doesn't close it.
        assert_eq!(split("```\n\n# not a heading\n```js\n"), ("", "```\n\n# not a heading\n```js\n"));
    }
}
