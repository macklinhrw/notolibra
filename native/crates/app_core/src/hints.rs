//! Link hints, as Vimium labels them: the browser's `f` and the graph's.

/// Vimium's hint characters (home row first).
pub const HINT_CHARS: &str = "sadfjklewcmpgh";

/// `n` labels of one length from [`HINT_CHARS`], so none begins another.
pub fn hint_labels(n: usize) -> Vec<String> {
    let chars: Vec<char> = HINT_CHARS.chars().collect();
    let mut length = 1;
    while chars.len().pow(length as u32) < n {
        length += 1;
    }
    (0..n)
        .map(|mut i| {
            let mut label = vec![chars[0]; length];
            for slot in label.iter_mut().rev() {
                *slot = chars[i % chars.len()];
                i /= chars.len();
            }
            label.into_iter().collect()
        })
        .collect()
}
