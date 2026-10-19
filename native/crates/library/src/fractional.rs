//! Fractional order keys, as the npm `fractional-indexing` package 4.0.0
//! (CC0) makes them with its default alphabets (base-62 digits, A–Z/a–z
//! integer heads): `generateKeyBetween` and `generateNKeysBetween`, which the
//! Electron app uses for folder order. The algorithm is
//! `canvas_core::fractional`'s, shared with drawings and artboards.

/// `generateKeyBetween(a, b)`: a key that sorts between `a` and `b` (`None`: the start or end).
pub fn key_between(a: Option<&str>, b: Option<&str>) -> Result<String, String> {
    canvas_core::fractional::generate_key_between(a, b)
}

/// `generateNKeysBetween(a, b, n)`.
pub fn keys_between(a: Option<&str>, b: Option<&str>, n: usize) -> Result<Vec<String>, String> {
    canvas_core::fractional::generate_n_keys_between(a, b, n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_package() {
        assert_eq!(key_between(None, None).unwrap(), "a0");
        assert_eq!(key_between(Some("a0"), None).unwrap(), "a1");
        assert_eq!(key_between(None, Some("a0")).unwrap(), "Zz");
        assert_eq!(key_between(Some("a0"), Some("a1")).unwrap(), "a0V");
        assert_eq!(key_between(Some("az"), None).unwrap(), "b00");
        assert_eq!(key_between(Some("a1"), Some("a0")).unwrap(), "a0V");
        assert_eq!(keys_between(None, None, 3).unwrap(), ["a0", "a1", "a2"]);
        assert_eq!(keys_between(Some("a0"), Some("a1"), 2).unwrap(), ["a0G", "a0V"]);
        assert!(key_between(Some("a00"), None).is_err());
        assert!(key_between(Some("!"), None).is_err());
    }
}
