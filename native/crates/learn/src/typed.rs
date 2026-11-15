//! A `type` review's answer, checked (docs/learn-language-courses.md,
//! section 3): the learner types it, it is compared with the field, a near
//! miss is shown as a difference, and the learner rates it as any review.
//!
//! The comparison ignores case, spacing at the ends and inside (runs of
//! spaces as one), the full-width forms of ASCII (`ＡＢＣ１２３` as `ABC123`,
//! the ideographic space as a space), and Markdown's emphasis in the field
//! (`**食べ**ます`). The difference is by characters, as Anki's
//! `{{type:…}}` shows it: what was typed right, what was missing, what was
//! extra.

/// How a typed answer compares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The same, once normalised.
    Right,
    /// Off by a little: at most one character in five (at least one).
    Near,
    Wrong,
}

impl Verdict {
    pub fn label(self) -> &'static str {
        match self {
            Verdict::Right => "Right",
            Verdict::Near => "Nearly",
            Verdict::Wrong => "Not quite",
        }
    }
}

/// One run of the difference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    /// Typed, and right.
    Same(String),
    /// In the answer, not typed.
    Missing(String),
    /// Typed, not in the answer.
    Extra(String),
}

/// A typed answer against the expected one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    pub verdict: Verdict,
    /// The difference, in order (normalised text).
    pub parts: Vec<Part>,
    /// The expected answer, as the field has it (emphasis taken off).
    pub expected: String,
}

/// Full-width ASCII as half-width, the ideographic space as a space.
fn half_width(c: char) -> char {
    match c {
        '\u{3000}' => ' ',
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFF01 + 0x21).unwrap_or(c),
        _ => c,
    }
}

/// A field's text as an answer: its first paragraph, Markdown's emphasis
/// and code marks taken off.
pub fn answer_text(field: &str) -> String {
    let first = field.trim().split("\n\n").next().unwrap_or("").trim();
    first.replace("**", "").replace("__", "").replace('`', "").trim().to_owned()
}

/// Text as compared: half-width, lowercase, spaces collapsed.
pub fn normalised(text: &str) -> String {
    let mapped: String = text.chars().map(half_width).flat_map(char::to_lowercase).collect();
    mapped.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `typed` against the field `expected`.
pub fn check(typed: &str, expected: &str) -> Checked {
    let expected_text = answer_text(expected);
    let (a, b) = (normalised(typed), normalised(&expected_text));
    let parts = diff(&a, &b);
    let distance: usize = parts
        .iter()
        .map(|p| match p {
            Part::Same(_) => 0,
            Part::Missing(t) | Part::Extra(t) => t.chars().count(),
        })
        .sum();
    let len = b.chars().count().max(1);
    let verdict = if a == b {
        Verdict::Right
    } else if !a.is_empty() && distance <= (len / 5).max(1) {
        Verdict::Near
    } else {
        Verdict::Wrong
    };
    Checked { verdict, parts, expected: expected_text }
}

/// The character difference of `typed` from `expected` (longest common
/// subsequence).
fn diff(typed: &str, expected: &str) -> Vec<Part> {
    let a: Vec<char> = typed.chars().collect();
    let b: Vec<char> = expected.chars().collect();
    // Long answers aren't worth a quadratic table: everything differs.
    if a.len() * b.len() > 250_000 {
        return vec![Part::Extra(typed.to_owned()), Part::Missing(expected.to_owned())];
    }
    let mut table = vec![vec![0u16; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            table[i][j] = if a[i] == b[j] { table[i + 1][j + 1] + 1 } else { table[i + 1][j].max(table[i][j + 1]) };
        }
    }
    let mut parts: Vec<Part> = Vec::new();
    let mut push = |part: Part| match (parts.last_mut(), &part) {
        (Some(Part::Same(t)), Part::Same(c)) | (Some(Part::Missing(t)), Part::Missing(c)) | (Some(Part::Extra(t)), Part::Extra(c)) => {
            t.push_str(c)
        }
        _ => parts.push(part),
    };
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            push(Part::Same(a[i].to_string()));
            i += 1;
            j += 1;
        } else if j < b.len() && (i == a.len() || table[i][j + 1] >= table[i + 1][j]) {
            push(Part::Missing(b[j].to_string()));
            j += 1;
        } else {
            push(Part::Extra(a[i].to_string()));
            i += 1;
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalised_matches_are_right() {
        assert_eq!(check("  Taberu ", "taberu").verdict, Verdict::Right);
        assert_eq!(check("ＴＡＢＥＲＵ", "taberu").verdict, Verdict::Right, "full-width");
        assert_eq!(check("to   eat", "To eat").verdict, Verdict::Right);
        assert_eq!(check("食べる", "**食べ**る").verdict, Verdict::Right, "emphasis in the field");
        assert_eq!(check("たべる", "たべる\n\nA second paragraph.").verdict, Verdict::Right);
    }

    #[test]
    fn a_near_miss_shows_its_difference() {
        let checked = check("tabru", "taberu");
        assert_eq!(checked.verdict, Verdict::Near);
        assert_eq!(checked.parts, vec![Part::Same("tab".into()), Part::Missing("e".into()), Part::Same("ru".into())]);
        let checked = check("tabbery", "taberu");
        assert_eq!(checked.verdict, Verdict::Wrong);
        assert_eq!(check("", "taberu").verdict, Verdict::Wrong);
        assert_eq!(check("のむ", "たべる").verdict, Verdict::Wrong);
    }
}
