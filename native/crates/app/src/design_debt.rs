//! The design-debt ratchet (docs/design-system.md, Verification): counts in
//! the app's source what the design system replaces, against budgets that
//! may only go down. New code uses `ui` (tokens, components, `ui::colors`)
//! instead; a migration lowers the budget to its new count.
//!
//! Checks (`*check*.rs`, `test.rs`) are left out: they draw fixtures, not
//! interface.

#![cfg(test)]

use std::path::Path;

/// `(what, pattern, budget)`; the budget is the count on October 21, 2026,
/// lowered as modules migrate.
const BUDGETS: &[(&str, &str, usize)] = &[
    ("per-module palette structs (use ui::colors)", r"(?m)^\s*(?:pub(?:\([a-z]+\))? )?struct (?:Pal|Colors|Palette)\b", 7),
    ("hard-coded interface fonts (use ui::FONT / font_ui)", r#"const UI_FONT\b|"\.SystemUIFont""#, 3),
    ("literal colours (use ui::colors roles)", r"\b(?:hsla|rgb|rgba)\(", 115),
    ("gpui-component paths (use ui components)", r"gpui_kit::component::", 72),
    // October 22, 2026 (docs/design-system.md, Corners and shadows).
    ("hand-rolled inner corners (use ui::radius::inside)", r"rounded\([^)]*radius::[A-Z]+\s*-\s*px", 0),
];

fn sources(dir: &Path, out: &mut Vec<(String, String)>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, out);
            continue;
        }
        let name = path.to_string_lossy().into_owned();
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if !file.ends_with(".rs") || name.contains("check") || file == "test.rs" || file == "design_debt.rs" {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(&path) {
            out.push((name, text));
        }
    }
}

#[test]
fn design_debt_only_goes_down() {
    let mut files = Vec::new();
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    assert!(files.len() > 100, "found {} source files", files.len());
    let mut over = Vec::new();
    for (what, pattern, budget) in BUDGETS {
        let pattern = regex::Regex::new(pattern).unwrap();
        let count: usize = files.iter().map(|(_, text)| pattern.find_iter(text).count()).sum();
        if count > *budget {
            let worst: Vec<String> = {
                let mut by_file: Vec<(usize, &str)> = files.iter().map(|(name, text)| (pattern.find_iter(text).count(), name.as_str())).filter(|(n, _)| *n > 0).collect();
                by_file.sort_by(|a, b| b.0.cmp(&a.0));
                by_file.iter().take(5).map(|(n, name)| format!("{name} {n}")).collect()
            };
            over.push(format!("{what}: {count} > budget {budget} ({})", worst.join(", ")));
        } else if count < *budget {
            println!("{what}: {count}, under budget {budget}: lower it in design_debt.rs");
        }
    }
    assert!(over.is_empty(), "new design debt:\n{}", over.join("\n"));
}
