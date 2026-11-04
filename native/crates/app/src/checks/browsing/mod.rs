//! Checks of `crate::browsing`, moved out of it (scripts/split/move-checks.py).

pub mod cookie_check;
#[cfg(target_os = "macos")]
pub mod check;
