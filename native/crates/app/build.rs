//! Stops the build when the app's source goes over a design-debt budget
//! (src/design_debt_rules.rs; docs/design-system.md, Verification), so a
//! hand-styled popup that lets input through, a scrollbar that scrolls away
//! and the rest can't come back unnoticed: the ratchet used to be only a
//! unit test, which nothing ran, and its budgets were quietly exceeded.

include!("src/design_debt_rules.rs");

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let dirs = debt_dirs(std::path::Path::new(env!("CARGO_MANIFEST_DIR")));
    // Only folders that exist: Cargo reruns the script on every build for a
    // missing path. `../applets` sees a new applet crate.
    for dir in dirs.iter().map(|d| d.as_path()).chain([std::path::Path::new("../applets")]).filter(|d| d.exists()) {
        println!("cargo:rerun-if-changed={}", dir.display());
    }
    let (over, _) = debt_report(&dirs);
    if !over.is_empty() {
        eprintln!("\nNew design debt (docs/design-system.md; use the `ui` crate instead):\n  {}\n", over.join("\n  "));
        std::process::exit(1);
    }
}
