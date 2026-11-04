/// Adds two numbers.
///
/// Works with any `u32`. See [`u32::checked_add`] for a checked version.
///
/// # Arguments
///
/// * `a` - The first number.
/// * `b` - The second number.
///
/// # Panics
///
/// Panics when the sum overflows.
///
/// # Examples
///
/// ```
/// assert_eq!(add(1, 2), 3);
/// ```
#[deprecated(note = "use checked_add")]
pub fn add(a: u32, b: u32) -> u32 { a + b }

fn main() {
    let x = Some(3);
    let y = x.unwrap();
    let mut v = Vec::new();
    v.push(y);
    #[allow(deprecated)]
    let z = add(1, 2);
    let s = String::from_utf8(vec![]);
    println!("{z} {s:?}");
}
