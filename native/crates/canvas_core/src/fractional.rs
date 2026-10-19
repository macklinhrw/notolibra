//! Fractional z-order keys: strings that sort between any two others, so
//! reordering a shape rewrites only that shape. A port of `fractional-indexing`
//! 4.0.0 (David Greenspan's algorithm, published by Rocicorp under CC0) with its
//! default alphabets, so keys match the ones the Electron app writes byte for byte.
//!
//! A key is an integer part (a head from `A-Za-z` giving its length, then base-62
//! digits) and an optional fraction without trailing zeros: `a0`, `a1`, `Zz`,
//! `a0V`, `b10`. Keys compare as plain strings.
//!
//! Strings are handled as UTF-16 code units, as JavaScript compares them. The
//! library reads digit values through a 256-entry table, so characters above
//! U+00FF in a digit position give it nonsense keys; here they are an error
//! (`invalid order key: …`). Every other input, including malformed keys, gives
//! the library's result or its error message (for an empty key JavaScript
//! throws a `TypeError` instead, and this returns `invalid order key head: `).

const DIGITS: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
/// Integer-part heads: `A-Z` for negative lengths, `a-z` for positive ones.
const INT_DIGITS: &[u8] = DIGITS.split_at(10).1;
const ZERO: u16 = b'0' as u16;

type Units = Vec<u16>;

/// Digit index of a code unit, as the library's 256-entry lookup table gives it
/// (0 for characters outside the alphabet); `None` above U+00FF.
fn lookup(alphabet: &[u8], unit: u16) -> Option<usize> {
    if unit > 255 {
        return None;
    }
    Some(alphabet.iter().position(|&c| c as u16 == unit).unwrap_or(0))
}

fn text(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}

fn units(s: &str) -> Units {
    s.encode_utf16().collect()
}

fn bad_digit(key: &[u16]) -> String {
    format!("invalid order key: {}", text(key))
}

fn digit(alphabet: &[u8], i: usize) -> u16 {
    alphabet[i] as u16
}

/// A key strictly between fractions `a` and `b` (`b` = `None` for no upper bound).
fn midpoint(a: &[u16], b: Option<&[u16]>) -> Result<Units, String> {
    if let Some(b) = b
        && a >= b
    {
        return Err(format!("{} >= {}", text(a), text(b)));
    }
    if a.last() == Some(&ZERO) || b.is_some_and(|b| b.last() == Some(&ZERO)) {
        return Err("trailing zero".into());
    }
    if let Some(b) = b
        && !b.is_empty()
    {
        // Strip the longest common prefix, padding `a` with zeros.
        let mut n = 0;
        while n < b.len() && a.get(n).copied().unwrap_or(ZERO) == b[n] {
            n += 1;
        }
        if n > 0 {
            let mut out = b[..n].to_vec();
            out.extend(midpoint(a.get(n..).unwrap_or(&[]), Some(&b[n..]))?);
            return Ok(out);
        }
    }
    let digit_a = match a.first() {
        Some(&unit) => lookup(DIGITS, unit).ok_or_else(|| bad_digit(a))?,
        None => 0,
    };
    let digit_b = match b {
        Some(b) => lookup(DIGITS, b.first().copied().unwrap_or(0)).ok_or_else(|| bad_digit(b))?,
        None => DIGITS.len(),
    };
    if digit_b as i64 - digit_a as i64 > 1 {
        // Math.round(0.5 * (a + b)) on non-negative integers.
        return Ok(vec![digit(DIGITS, (digit_a + digit_b).div_ceil(2))]);
    }
    if let Some(b) = b
        && b.len() > 1
    {
        return Ok(b[..1].to_vec());
    }
    // `b` is absent or one digit, the one after `a`'s first: keep that and go deeper.
    let mut out = vec![digit(DIGITS, digit_a)];
    out.extend(midpoint(a.get(1..).unwrap_or(&[]), None)?);
    Ok(out)
}

/// The integer-part length a head implies.
fn integer_length(head: Option<u16>) -> Result<usize, String> {
    if let Some(head) = head
        && let Some(i) = lookup(INT_DIGITS, head)
        && INT_DIGITS[i] as u16 == head
    {
        let half = INT_DIGITS.len() / 2;
        return Ok(if i < half { half - i + 1 } else { i - half + 2 });
    }
    Err(format!("invalid order key head: {}", head.map(|h| text(&[h])).unwrap_or_default()))
}

fn integer_part(key: &[u16]) -> Result<&[u16], String> {
    let length = integer_length(key.first().copied())?;
    if length > key.len() {
        return Err(format!("invalid order key: {}", text(key)));
    }
    Ok(&key[..length])
}

fn validate_integer(int: &[u16]) -> Result<(), String> {
    if int.len() != integer_length(int.first().copied())? {
        return Err(format!("invalid integer part of order key: {}", text(int)));
    }
    Ok(())
}

/// `A000…0` (26 zeros): the smallest integer, which no valid key may equal.
fn is_smallest_integer(key: &[u16]) -> bool {
    key.len() == 1 + INT_DIGITS.len() / 2 && key[0] == INT_DIGITS[0] as u16 && key[1..].iter().all(|&u| u == ZERO)
}

fn validate_order_key(key: &[u16]) -> Result<(), String> {
    if is_smallest_integer(key) {
        return Err(format!("invalid order key: {}", text(key)));
    }
    let int = integer_part(key)?;
    if key[int.len()..].last() == Some(&ZERO) {
        return Err(format!("invalid order key: {}", text(key)));
    }
    Ok(())
}

/// The integer after `x`, resizing it when the head changes; `None` past the largest.
fn increment_integer(x: &[u16]) -> Result<Option<Units>, String> {
    step_integer(x, true)
}

/// The integer before `x`; `None` before the smallest.
fn decrement_integer(x: &[u16]) -> Result<Option<Units>, String> {
    step_integer(x, false)
}

fn step_integer(x: &[u16], up: bool) -> Result<Option<Units>, String> {
    validate_integer(x)?;
    let head = x[0];
    let (wrap, fill) = if up { (DIGITS.len() as i64, ZERO) } else { (-1, digit(DIGITS, DIGITS.len() - 1)) };
    // Walk the digits right to left, wrapping maxed-out (or zero) digits, until one can step.
    let mut trailing: Units = Vec::new();
    for i in (1..x.len()).rev() {
        let d = lookup(DIGITS, x[i]).ok_or_else(|| bad_digit(x))? as i64 + if up { 1 } else { -1 };
        if d == wrap {
            trailing.insert(0, fill);
        } else {
            let mut out = vec![head];
            out.extend_from_slice(&x[1..i]);
            out.push(digit(DIGITS, d as usize));
            out.extend(trailing);
            return Ok(Some(out));
        }
    }
    let head_index = lookup(INT_DIGITS, head).unwrap_or(0);
    if (up && head_index == INT_DIGITS.len() - 1) || (!up && head_index == 0) {
        return Ok(None);
    }
    let h = INT_DIGITS[if up { head_index + 1 } else { head_index - 1 }] as u16;
    let delta = integer_length(Some(h))? as i64 - integer_length(Some(head))? as i64;
    let mut out = vec![h];
    if delta > 0 {
        out.extend(trailing);
        out.push(fill);
    } else if delta < 0 {
        out.extend(trailing.into_iter().skip(1));
    } else {
        out.extend(trailing);
    }
    Ok(Some(out))
}

fn key_between(a: Option<&[u16]>, b: Option<&[u16]>) -> Result<Units, String> {
    if let Some(a) = a {
        validate_order_key(a)?;
    }
    if let Some(b) = b {
        validate_order_key(b)?;
    }
    // Either order is accepted.
    let (a, b) = match (a, b) {
        (Some(x), Some(y)) if x > y => (Some(y), Some(x)),
        pair => pair,
    };
    match (a, b) {
        (None, None) => Ok(vec![INT_DIGITS[INT_DIGITS.len() / 2] as u16, ZERO]),
        (None, Some(b)) => {
            let ib = integer_part(b)?;
            let fb = &b[ib.len()..];
            if is_smallest_integer(ib) {
                let mut out = ib.to_vec();
                out.extend(midpoint(&[], Some(fb))?);
                return Ok(out);
            }
            if ib < b {
                return Ok(ib.to_vec());
            }
            decrement_integer(ib)?.ok_or_else(|| "cannot decrement any more".to_string())
        }
        (Some(a), None) => {
            let ia = integer_part(a)?;
            let fa = &a[ia.len()..];
            match increment_integer(ia)? {
                Some(i) => Ok(i),
                None => {
                    let mut out = ia.to_vec();
                    out.extend(midpoint(fa, None)?);
                    Ok(out)
                }
            }
        }
        (Some(a), Some(b)) => {
            let (ia, ib) = (integer_part(a)?, integer_part(b)?);
            let (fa, fb) = (&a[ia.len()..], &b[ib.len()..]);
            if ia == ib {
                let mut out = ia.to_vec();
                out.extend(midpoint(fa, Some(fb))?);
                return Ok(out);
            }
            let i = increment_integer(ia)?.ok_or_else(|| "cannot increment any more".to_string())?;
            if i.as_slice() < b {
                return Ok(i);
            }
            let mut out = ia.to_vec();
            out.extend(midpoint(fa, None)?);
            Ok(out)
        }
    }
}

/// A key that sorts between `a` and `b` (`None`: the start or end), in either order.
/// `generate_key_between(None, None)` is `"a0"`; appending gives `a1`, `a2`, ….
pub fn generate_key_between(a: Option<&str>, b: Option<&str>) -> Result<String, String> {
    let (a, b) = (a.map(units), b.map(units));
    key_between(a.as_deref(), b.as_deref()).map(|key| text(&key))
}

/// `n` distinct sorted keys between `a` and `b`: consecutive integers when one
/// side is open, otherwise short keys spread by bisection. As in the library,
/// `n = 0` returns no keys without checking the bounds, and bounds given in
/// descending order give keys in descending order.
pub fn generate_n_keys_between(a: Option<&str>, b: Option<&str>, n: usize) -> Result<Vec<String>, String> {
    let (a, b) = (a.map(units), b.map(units));
    let mut out = Vec::with_capacity(n);
    n_keys(a.as_deref(), b.as_deref(), n, &mut out)?;
    Ok(out.iter().map(|key| text(key)).collect())
}

fn n_keys(a: Option<&[u16]>, b: Option<&[u16]>, n: usize, out: &mut Vec<Units>) -> Result<(), String> {
    match n {
        0 => return Ok(()),
        1 => {
            out.push(key_between(a, b)?);
            return Ok(());
        }
        _ => {}
    }
    match (a, b) {
        (_, None) => {
            let mut c = key_between(a, None)?;
            for _ in 1..n {
                let next = key_between(Some(&c), None)?;
                out.push(std::mem::replace(&mut c, next));
            }
            out.push(c);
        }
        (None, Some(b)) => {
            let start = out.len();
            let mut c = key_between(None, Some(b))?;
            for _ in 1..n {
                let next = key_between(None, Some(&c))?;
                out.push(std::mem::replace(&mut c, next));
            }
            out.push(c);
            out[start..].reverse();
        }
        (Some(a), Some(b)) => {
            let mid = n / 2;
            let c = key_between(Some(a), Some(b))?;
            n_keys(Some(a), Some(&c), mid, out)?;
            out.push(c.clone());
            n_keys(Some(&c), Some(b), n - mid - 1, out)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(a: Option<&str>, b: Option<&str>) -> String {
        generate_key_between(a, b).unwrap()
    }

    #[test]
    fn basics() {
        assert_eq!(key(None, None), "a0");
        assert_eq!(key(Some("a0"), None), "a1");
        assert_eq!(key(None, Some("a0")), "Zz");
        assert_eq!(key(Some("a0"), Some("a1")), "a0V");
        assert_eq!(key(Some("a1"), Some("a0")), "a0V", "bounds in either order");
        assert_eq!(key(Some("az"), None), "b00");
        assert_eq!(key(None, Some("b00")), "az");
        assert_eq!(generate_key_between(Some("a0"), Some("a0")), Err(" >= ".into()));
        assert_eq!(generate_key_between(Some("a00"), None), Err("invalid order key: a00".into()));
        assert_eq!(generate_key_between(Some("?0"), None), Err("invalid order key head: ?".into()));
        assert_eq!(generate_key_between(Some(""), None), Err("invalid order key head: ".into()));
        assert!(generate_key_between(Some("a0€"), Some("a1")).is_err());
        assert_eq!(generate_n_keys_between(Some("a0"), Some("a1"), 3).unwrap(), vec!["a0G", "a0V", "a0l"]);
        assert_eq!(generate_n_keys_between(Some("bad"), None, 0).unwrap(), Vec::<String>::new());
    }
}
