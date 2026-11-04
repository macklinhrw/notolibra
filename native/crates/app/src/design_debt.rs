//! The design-debt ratchet's unit test (docs/design-system.md,
//! Verification). The rules are in `design_debt_rules.rs`; the build script
//! applies the same ones to every build, so going over a budget stops
//! `cargo build`, not only this test.

#![cfg(test)]

mod rules {
    include!("design_debt_rules.rs");
}

#[test]
fn design_debt_only_goes_down() {
    let (over, under) = rules::debt_report(&rules::debt_dirs(std::path::Path::new(env!("CARGO_MANIFEST_DIR"))));
    for line in under {
        println!("{line}");
    }
    assert!(over.is_empty(), "new design debt:\n{}", over.join("\n"));
}
