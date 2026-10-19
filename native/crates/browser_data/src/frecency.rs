//! Frecency: how often and how recently a page was visited, as one number
//! for ranking address-bar suggestions.
//!
//! Each visit is worth its transition's weight (Firefox's visit bonuses:
//! typed 2000, link 100, bookmark 75…), decaying by half every
//! [`HALF_LIFE_DAYS`]. A page's score is the sum over its visits, plus a
//! bonus while it is bookmarked (as if visited when it was bookmarked), so
//! a bookmark never opened still ranks.
//!
//! Every score decays at the same rate, so ranking by the score at any fixed
//! moment gives the order at every moment. The store keeps
//! `ln(score at FRECENCY_EPOCH)`, which never needs recomputing as time
//! passes (Firefox recomputes its frecencies in idle time instead), adding a
//! visit is one log-add, and the logarithm keeps the numbers small: a visit
//! years from the epoch only adds `λ·days`. [`current`] turns it back into
//! today's score where an absolute value matters.

/// Days for a visit's weight to halve.
pub const HALF_LIFE_DAYS: f64 = 30.;

/// The moment stored scores are measured at: 2020-01-01T00:00:00Z.
pub const FRECENCY_EPOCH_MS: i64 = 1_577_836_800_000;

const DAY_MS: f64 = 86_400_000.;

/// Decay per day.
fn lambda() -> f64 {
    std::f64::consts::LN_2 / HALF_LIFE_DAYS
}

/// What a bookmark adds while it exists (Firefox's unvisited-bookmark bonus).
pub const BOOKMARK_BONUS: f64 = 140.;

/// `ln` of a visit's contribution at the epoch, or None when it adds nothing.
pub fn visit_term(weight: f64, time_ms: i64) -> Option<f64> {
    (weight > 0.).then(|| weight.ln() + lambda() * (time_ms - FRECENCY_EPOCH_MS) as f64 / DAY_MS)
}

/// `ln(e^a + e^b)` with None as zero.
pub fn log_add(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (None, x) | (x, None) => x,
        (Some(a), Some(b)) => {
            let (high, low) = if a > b { (a, b) } else { (b, a) };
            Some(high + (low - high).exp().ln_1p())
        }
    }
}

/// The stored value for a set of (weight, time) contributions.
pub fn score(terms: impl IntoIterator<Item = (f64, i64)>) -> Option<f64> {
    terms.into_iter().fold(None, |sum, (weight, time)| log_add(sum, visit_term(weight, time)))
}

/// A stored value as the score at `now_ms`.
pub fn current(stored: f64, now_ms: i64) -> f64 {
    (stored - lambda() * (now_ms - FRECENCY_EPOCH_MS) as f64 / DAY_MS).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400_000;
    const NOW: i64 = 1_792_000_000_000;

    #[test]
    fn a_visit_halves_every_half_life() {
        let stored = score([(100., NOW)]).unwrap();
        assert!((current(stored, NOW) - 100.).abs() < 1e-6);
        assert!((current(stored, NOW + 30 * DAY) - 50.).abs() < 1e-6);
        assert!((current(stored, NOW + 60 * DAY) - 25.).abs() < 1e-6);
    }

    #[test]
    fn scores_add_and_order_never_changes() {
        let often_long_ago = score((0..20).map(|i| (100., NOW - 200 * DAY - i * DAY))).unwrap();
        let once_today = score([(100., NOW)]).unwrap();
        let typed_last_week = score([(2000., NOW - 7 * DAY)]).unwrap();
        assert!(once_today > often_long_ago);
        assert!(typed_last_week > once_today);
        // The same order a year on: the stored values don't change.
        for later in [NOW, NOW + 365 * DAY] {
            assert!(current(typed_last_week, later) > current(once_today, later));
            assert!(current(once_today, later) > current(often_long_ago, later));
        }
        // Two visits score twice one.
        let twice = score([(100., NOW), (100., NOW)]).unwrap();
        assert!((current(twice, NOW) - 200.).abs() < 1e-6);
    }

    #[test]
    fn zero_weights_add_nothing() {
        assert_eq!(score([(0., NOW)]), None);
        assert_eq!(score([(0., NOW), (100., NOW)]), score([(100., NOW)]));
    }

    #[test]
    fn stays_finite_for_centuries() {
        let far = score([(2000., FRECENCY_EPOCH_MS + 300 * 365 * DAY)]).unwrap();
        assert!(far.is_finite());
    }
}
