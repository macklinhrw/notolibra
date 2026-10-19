//! The few JavaScript semantics the format depends on: `Math.round`, string
//! lengths and slices in UTF-16 units, and `String.prototype.trim`.

/// `Math.round(x)`: halves round toward +∞ (`Math.round(-2.5)` is -2), unlike
/// `f64::round`.
pub fn round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let floor = x.floor();
    if x - floor >= 0.5 { floor + 1. } else { floor }
}

/// `s.slice(0, limit)` in UTF-16 units. A character straddling the limit is
/// dropped (JavaScript would keep its high surrogate alone, which Rust
/// strings can't hold).
pub fn slice_units(s: &str, limit: usize) -> &str {
    let mut units = 0;
    for (at, c) in s.char_indices() {
        units += c.len_utf16();
        if units > limit {
            return &s[..at];
        }
    }
    s
}

/// The length JavaScript reports (`s.length`).
pub fn units(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// `String.prototype.trim`: Unicode white space, line terminators and the
/// byte-order mark, which `str::trim` keeps.
pub fn trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || c == '\u{FEFF}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_like_math_round() {
        assert_eq!(round(2.5), 3.);
        assert_eq!(round(-2.5), -2.);
        assert_eq!(round(-2.6), -3.);
        assert_eq!(round(0.49999999999999994), 0.);
        assert_eq!(slice_units("a😀b", 2), "a");
        assert_eq!(slice_units("a😀b", 3), "a😀");
        assert_eq!(trim("\u{FEFF} x \n"), "x");
    }
}
