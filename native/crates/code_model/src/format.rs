//! Port of `src/code/editor/format.ts`: turning a formatter's whole-file
//! replacement into edits of the lines that changed.
//!
//! Offsets are UTF-8 bytes.

use crate::plans::Edit;

/// The lines of a text, each with its `"\n"`; a last line without one only
/// when it isn't empty (`/[^\n]*\n|[^\n]+$/g`).
fn lines_of(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

/// Break one big replacement (a formatter often returns the whole file)
/// into the lines that really changed. Small edits keep cursors, anchors and
/// the undo step honest. `base` is where `before` sits in the document.
pub fn minimal_edits(before: &str, after: &str, base: usize) -> Vec<Edit> {
    if before == after {
        return Vec::new();
    }
    let a = lines_of(before);
    let b = lines_of(after);
    let mut head = 0;
    while head < a.len() && head < b.len() && a[head] == b[head] {
        head += 1;
    }
    let mut tail = 0;
    while tail < a.len() - head && tail < b.len() - head && a[a.len() - 1 - tail] == b[b.len() - 1 - tail] {
        tail += 1;
    }
    let x = &a[head..a.len() - tail];
    let y = &b[head..b.len() - tail];
    let mut offsets = Vec::with_capacity(a.len() + 1);
    offsets.push(0);
    for line in &a {
        offsets.push(offsets.last().unwrap() + line.len());
    }
    let mut edits = Vec::new();
    // Rows [i0, i1) of x become rows [j0, j1) of y.
    let mut change = |i0: usize, i1: usize, j0: usize, j1: usize| {
        edits.push(Edit::new(base + offsets[head + i0], base + offsets[head + i1], y[j0..j1].concat()));
    };

    if x.len() * y.len() > 4_000_000 {
        change(0, x.len(), 0, y.len());
        return edits;
    }
    // Longest common subsequence of the lines in between.
    let w = y.len() + 1;
    let mut table = vec![0u32; (x.len() + 1) * w];
    for i in (0..x.len()).rev() {
        for j in (0..y.len()).rev() {
            table[i * w + j] =
                if x[i] == y[j] { table[(i + 1) * w + j + 1] + 1 } else { table[(i + 1) * w + j].max(table[i * w + j + 1]) };
        }
    }
    let (mut i, mut j, mut si, mut sj) = (0, 0, 0, 0);
    while i < x.len() || j < y.len() {
        if i < x.len() && j < y.len() && x[i] == y[j] {
            if i > si || j > sj {
                change(si, i, sj, j);
            }
            i += 1;
            j += 1;
            si = i;
            sj = j;
        } else if j < y.len() && (i == x.len() || table[i * w + j + 1] >= table[(i + 1) * w + j]) {
            j += 1;
        } else {
            i += 1;
        }
    }
    if i > si || j > sj {
        change(si, i, sj, j);
    }
    edits
}
