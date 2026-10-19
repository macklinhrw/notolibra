//! The [`Text`] implementations for `str`, `String` and [`Rope`] agree.

use ropey::Rope;

use crate::Text;

const TEXTS: &[&str] = &[
    "",
    "a",
    "a\n",
    "\n\n",
    "héllo\nwörld\n",
    "x\r\ny\rz",
    "日本\n語😀x\n\tend",
    "one\ntwo\nthree\nfour",
];

fn boundaries(text: &str) -> Vec<usize> {
    (0..=text.len()).filter(|&at| text.is_char_boundary(at)).collect()
}

fn check<A: Text + ?Sized, B: Text + ?Sized>(text: &str, a: &A, b: &B) {
    assert_eq!(a.len(), b.len(), "{text:?}");
    assert_eq!(a.line_count(), b.line_count(), "{text:?}");
    for row in 0..a.line_count() + 2 {
        assert_eq!(a.line(row), b.line(row), "{text:?} line {row}");
        assert_eq!(a.line_start(row), b.line_start(row), "{text:?} start {row}");
        assert_eq!(a.line_end(row), b.line_end(row), "{text:?} end {row}");
        for column in [0, 1, 2, 3, 100] {
            let at = a.line_start(row.min(a.line_count() - 1)) + column;
            if text.is_char_boundary(at.min(text.len())) {
                assert_eq!(a.offset_at(row, column), b.offset_at(row, column), "{text:?} offset_at {row} {column}");
            }
        }
    }
    let points = boundaries(text);
    for &at in &points {
        assert_eq!(a.point_at(at), b.point_at(at), "{text:?} point_at {at}");
        for &to in &points {
            assert_eq!(a.slice(at, to), b.slice(at, to), "{text:?} slice {at}..{to}");
        }
    }
    assert_eq!(a.point_at(text.len() + 5), b.point_at(text.len() + 5));
}

#[test]
fn rope_string_and_str_agree() {
    for &text in TEXTS {
        let rope = Rope::from_str(text);
        let owned = text.to_string();
        check(text, text, &rope);
        check(text, text, &owned);
    }
}

#[test]
fn lines_break_at_newlines_only() {
    let text = "日本\n語😀x\n\tend\n";
    let rope = Rope::from_str(text);
    let owned = text.to_string();
    for t in [&rope as &dyn Text, &owned as &dyn Text] {
        assert_eq!(t.line_count(), 4);
        assert_eq!(t.line(1), "語😀x");
        assert_eq!(t.line(3), "");
        assert_eq!(t.line_start(1), 7);
        assert_eq!(t.line_end(1), 15);
        assert_eq!(t.point_at(10), (1, 3));
        assert_eq!(t.offset_at(1, 99), 15);
        assert_eq!(t.offset_at(9, 0), text.len());
        assert_eq!(t.slice(7, 10), "語");
        assert_eq!(t.slice(10, 7), "");
    }
    let crlf = Rope::from_str("x\r\ny\rz\u{2028}w");
    assert_eq!(crlf.line_count(), 2);
    assert_eq!(Text::line(&crlf, 0), "x\r");
    assert_eq!(Text::line(&crlf, 1), "y\rz\u{2028}w");
}

#[test]
fn long_ropes_read_lines_across_chunks() {
    let text: String = (0..2000).map(|n| format!("line {n} é😀\n")).collect();
    let rope = Rope::from_str(&text);
    check_lines(&text, &rope);
}

fn check_lines(text: &str, rope: &Rope) {
    // Rope's own `line` and `slice` (by characters) shadow the trait's.
    let rope: &dyn Text = rope;
    assert_eq!(rope.line_count(), text.line_count());
    for row in (0..text.line_count()).step_by(97) {
        assert_eq!(rope.line(row), text.line(row));
        assert_eq!(rope.line_start(row), text.line_start(row));
        assert_eq!(rope.line_end(row), text.line_end(row));
    }
    let start = text.line_start(1000);
    assert_eq!(rope.slice(start - 17, start + 34), text.slice(start - 17, start + 34));
    assert_eq!(rope.point_at(start + 3), (1000, 3));
}
