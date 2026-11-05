//! The app crate's folder in this checkout, for tests and checks that read
//! fixtures. Found when the program runs, not compiled in, so no build
//! records a checkout's path: a worktree's build folder, cloned from the main
//! checkout's, then reuses its compiled app and incremental cache
//! (scripts/worktree-setup).

use std::path::PathBuf;

/// `native/crates/app`: from Cargo's variable when Cargo runs the program
/// (`cargo test`, `cargo run`), else above the binary (`native/target/<profile>/…`).
pub fn app_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("CARGO_MANIFEST_DIR") {
        return dir.into();
    }
    let exe = std::env::current_exe().unwrap_or_default();
    exe.ancestors()
        .map(|dir| dir.join("crates/app"))
        .find(|dir| dir.join("Cargo.toml").is_file())
        .unwrap_or_else(|| PathBuf::from("crates/app"))
}
