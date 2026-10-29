//! Roving focus: arrow keys move between the items of a group (radios,
//! segments, tabs), skipping disabled ones and wrapping at the ends, while
//! Tab enters and leaves the group as one stop.

use gpui_kit::Axis;

/// The item the arrow key `key` moves to from `current`, among `enabled`
/// (one per item); `None` for other keys or when nothing else is enabled.
/// Home and End go to the first and last enabled item.
pub fn next(current: usize, enabled: &[bool], key: &str, axis: Axis) -> Option<usize> {
    let len = enabled.len();
    if len == 0 {
        return None;
    }
    let step: isize = match (key, axis) {
        ("right", Axis::Horizontal) | ("down", Axis::Vertical) => 1,
        ("left", Axis::Horizontal) | ("up", Axis::Vertical) => -1,
        ("home", _) => return enabled.iter().position(|e| *e),
        ("end", _) => return enabled.iter().rposition(|e| *e),
        _ => return None,
    };
    let mut at = current.min(len - 1) as isize;
    for _ in 0..len {
        at = (at + step).rem_euclid(len as isize);
        if enabled[at as usize] {
            return (at as usize != current).then_some(at as usize);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_wraps_and_skips_disabled() {
        let all = [true, true, true];
        assert_eq!(next(0, &all, "right", Axis::Horizontal), Some(1));
        assert_eq!(next(2, &all, "right", Axis::Horizontal), Some(0));
        assert_eq!(next(0, &all, "left", Axis::Horizontal), Some(2));
        assert_eq!(next(0, &all, "down", Axis::Horizontal), None);
        assert_eq!(next(0, &all, "down", Axis::Vertical), Some(1));
        assert_eq!(next(0, &[true, false, true], "right", Axis::Horizontal), Some(2));
        assert_eq!(next(0, &[true, false, false], "right", Axis::Horizontal), None);
        assert_eq!(next(1, &[false, true, true, false], "home", Axis::Horizontal), Some(1));
        assert_eq!(next(1, &[false, true, true, false], "end", Axis::Horizontal), Some(2));
        assert_eq!(next(0, &[], "right", Axis::Horizontal), None);
    }
}
