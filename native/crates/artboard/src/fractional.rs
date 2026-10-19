//! Fractional z-order keys, as the npm `fractional-indexing` package (4.0,
//! Rocicorp's algorithm, CC0) generates them with its defaults: base-62
//! fraction digits and A–Z, a–z integer heads. Boards written by either app
//! must order alike and new keys must be the ones Electron would choose; the
//! algorithm is `canvas_core::fractional`'s, shared with drawings and libraries.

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
        assert_eq!(key_between(Some("a1"), Some("a2")).unwrap(), "a1V");
        assert_eq!(key_between(Some("a0V"), Some("a1")).unwrap(), "a0l");
        assert_eq!(key_between(Some("Zz"), Some("a0")).unwrap(), "ZzV");
        assert_eq!(key_between(Some("Zz"), Some("a01")).unwrap(), "a0");
        assert_eq!(key_between(None, Some("a0V")).unwrap(), "a0");
        assert_eq!(key_between(Some("b125"), None).unwrap(), "b13");
        assert_eq!(key_between(Some("az"), None).unwrap(), "b00");
        assert_eq!(key_between(Some("Zy"), None).unwrap(), "Zz");
        assert_eq!(key_between(Some("a0"), Some("a0V")).unwrap(), "a0G");
        assert_eq!(key_between(Some("a1"), Some("a0")).unwrap(), "a0V");
        assert_eq!(key_between(Some("zzzzzzzzzzzzzzzzzzzzzzzzzzz"), None).unwrap(), "zzzzzzzzzzzzzzzzzzzzzzzzzzzV");
        assert_eq!(key_between(None, Some("A00000000000000000000000001")).unwrap(), "A00000000000000000000000000");
        assert!(key_between(Some("a00"), None).is_err());
        assert!(key_between(Some("a0"), Some("a0")).is_err());
        assert_eq!(keys_between(None, None, 3).unwrap(), ["a0", "a1", "a2"]);
        assert_eq!(keys_between(Some("a0"), None, 2).unwrap(), ["a1", "a2"]);
        assert_eq!(keys_between(None, Some("a0"), 2).unwrap(), ["Zy", "Zz"]);
        assert_eq!(keys_between(Some("a0"), Some("a1"), 3).unwrap(), ["a0G", "a0V", "a0l"]);
    }
}
