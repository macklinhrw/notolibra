//! Checks of `crate::browsing`, moved out of it (scripts/split/move-checks.py).

#[cfg(target_os = "macos")]
pub mod check;
pub mod cookie_check;
