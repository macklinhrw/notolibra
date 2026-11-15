//! Exact durations, in whole notes.

use std::cmp::Ordering;
use std::ops::{Add, Div, Mul, Sub};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Frac {
    pub num: i64,
    pub den: i64,
}

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a.abs().max(1) } else { gcd(b, a % b) }
}

impl Frac {
    pub const ZERO: Frac = Frac { num: 0, den: 1 };

    pub fn new(num: i64, den: i64) -> Frac {
        let den = if den == 0 { 1 } else { den };
        let g = gcd(num, den);
        let sign = if den < 0 { -1 } else { 1 };
        Frac { num: sign * num / g, den: sign * den / g }
    }

    pub fn int(n: i64) -> Frac {
        Frac { num: n, den: 1 }
    }

    pub fn floor(self) -> i64 {
        self.num.div_euclid(self.den)
    }

    pub fn is_zero(self) -> bool {
        self.num == 0
    }

    pub fn to_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    /// The length of a note value: `log` 0 is a whole note, 1 a half, -1 a
    /// breve, each dot adding half the last.
    pub fn of_value(log: i32, dots: u32) -> Frac {
        let base = if log >= 0 { Frac::new(1, 1 << log) } else { Frac::int(1 << -log) };
        let mut total = base;
        let mut part = base;
        for _ in 0..dots {
            part = part * Frac::new(1, 2);
            total = total + part;
        }
        total
    }
}

impl Add for Frac {
    type Output = Frac;
    fn add(self, o: Frac) -> Frac {
        Frac::new(self.num * o.den + o.num * self.den, self.den * o.den)
    }
}

impl Sub for Frac {
    type Output = Frac;
    fn sub(self, o: Frac) -> Frac {
        Frac::new(self.num * o.den - o.num * self.den, self.den * o.den)
    }
}

impl Mul for Frac {
    type Output = Frac;
    fn mul(self, o: Frac) -> Frac {
        Frac::new(self.num * o.num, self.den * o.den)
    }
}

impl Div for Frac {
    type Output = Frac;
    fn div(self, o: Frac) -> Frac {
        Frac::new(self.num * o.den, self.den * o.num)
    }
}

impl PartialOrd for Frac {
    fn partial_cmp(&self, o: &Frac) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl Ord for Frac {
    fn cmp(&self, o: &Frac) -> Ordering {
        (self.num as i128 * o.den as i128).cmp(&(o.num as i128 * self.den as i128))
    }
}

/// Splits `length` into written note values (largest first, up to two
/// dots), as a note crossing a barline is split into tied notes.
pub fn note_values(mut length: Frac) -> Vec<(i32, u32)> {
    let mut out = Vec::new();
    while length > Frac::ZERO && out.len() < 16 {
        let found = (-1..=7).flat_map(|log| [(log, 2), (log, 1), (log, 0)]).find(|&(log, dots)| Frac::of_value(log, dots) <= length);
        let Some((log, dots)) = found else { break };
        out.push((log, dots));
        length = length - Frac::of_value(log, dots);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values() {
        assert_eq!(Frac::of_value(2, 1), Frac::new(3, 8));
        assert_eq!(Frac::of_value(-1, 0), Frac::int(2));
        assert_eq!(note_values(Frac::new(5, 8)), vec![(1, 0), (3, 0)]);
        assert_eq!(note_values(Frac::new(3, 4)), vec![(1, 1)]);
    }
}
