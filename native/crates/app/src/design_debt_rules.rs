// The design-debt ratchet's rules (docs/design-system.md, Verification),
// shared by the build script (build.rs), which stops the build when new code
// goes over a budget, and the unit test (src/design_debt.rs). Included with
// `include!`, so plain items only.
//
// Each rule counts, in the app's source (every crate it is split into,
// `debt_dirs`), something the design system
// replaces, against a budget that may only go down. New code uses `ui`
// (tokens, components, `ui::colors`) instead; a migration lowers the budget
// to its new count. Checks (`*check*.rs`, `test.rs`) are left out: they draw
// fixtures, not interface.

// `(what, pattern, budget)`; the budget is the count on October 21, 2026,
// lowered as modules migrate.
pub const BUDGETS: &[(&str, &str, usize)] = &[
    // October 30, 2026: raised by one (Learn's explainer palette, colours
    // its documents name in hex) and literal colours by two (its hex parsing,
    // the launcher's shadow), added while the ratchet was only a test nothing
    // ran; build.rs enforces it on every build since.
    ("per-module palette structs (use ui::colors)", r"(?m)^\s*(?:pub(?:\([a-z]+\))? )?struct (?:Pal|Colors|Palette)\b", 8),
    ("hard-coded interface fonts (use ui::FONT / font_ui)", r#"const UI_FONT\b|"\.SystemUIFont""#, 3),
    ("literal colours (use ui::colors roles)", r"\b(?:hsla|rgb|rgba)\(", 117),
    ("gpui-component paths (use ui components)", r"gpui_kit::component::", 50),
    // October 22, 2026 (docs/design-system.md, Corners and shadows).
    ("hand-rolled inner corners (use ui::radius::inside)", r"rounded\([^)]*radius::[A-Z]+\s*-\s*px", 0),
    // October 30, 2026: popups that let the wheel and clicks through to what
    // they cover. Floating surfaces come from `ui::floating_surface` or
    // `ui::Panel`, which take the pointer; a shadow added by hand means a
    // hand-styled surface that may not.
    ("hand-rolled floating surfaces (use ui::floating_surface / ui::Panel)", r"\.elevation\(", 8),
    // A scrollbar on the scrolling element itself scrolls away with the
    // content (its thumb looks stuck): put it on a frame around it.
    // October 30, 2026 (hover lag): a hover handler's `cx.notify()` says the
    // view's data changed, so every view that read it was built again (the
    // whole workspace for a hover in a pane); `cx.notify_visual()` redraws
    // only the view. And `window.refresh()` builds the whole window from
    // scratch: never for a change one view shows.
    ("cx.notify() in a hover handler (use cx.notify_visual())", r"(?s)\.on_hover\(cx\.listener\(.{0,300}?cx\.notify\(\)", 0),
    ("window.refresh() (rebuilds the whole window; notify the view)", r"window\.refresh\(\)", 13),
    ("scrollbars on the scrolling element (put vertical_scrollbar on a frame)", r"overflow_y_scroll\(\)\s*(?:\.track_scroll\([^)]*\)\s*)?\.vertical_scrollbar\(", 0),
    // November 3, 2026 (docs/keymaps.md): every key is data in the shortcut
    // registry, which menus, tooltips, the Commands palette and Settings →
    // Hotkeys read. The one call is the registry's own (`keymap::install`);
    // a new key is an entry in `keymap/defaults.rs`.
    ("key bindings outside the shortcut registry (add them to keymap/defaults.rs)", r"KeyBinding::(?:new|load)\(|\.bind_keys\(", 2),
];

/// The app's source folders: the app crate's and those of the crates it is
/// split into (native/README.md → Crates): `app_core`, `note_editor` and
/// every applet's under `crates/applets/`. `app_dir` is the app crate's folder.
pub fn debt_dirs(app_dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let crates = app_dir.join("..");
    let mut dirs = vec![app_dir.join("src"), crates.join("app_core/src"), crates.join("note_editor/src")];
    if let Ok(entries) = std::fs::read_dir(crates.join("applets")) {
        let mut applets: Vec<_> = entries.flatten().map(|e| e.path().join("src")).filter(|p| p.is_dir()).collect();
        applets.sort();
        dirs.extend(applets);
    }
    dirs
}

/// The app's source files outside checks: (path, text).
pub fn debt_sources(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            debt_sources(&path, out);
            continue;
        }
        let name = path.to_string_lossy().into_owned();
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if !file.ends_with(".rs") || name.contains("check") || file == "test.rs" || file.starts_with("design_debt") {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(&path) {
            out.push((name, text));
        }
    }
}

/// Each rule over its budget (with the files that have the most), and each
/// one under it (its budget should come down).
pub fn debt_report(dirs: &[std::path::PathBuf]) -> (Vec<String>, Vec<String>) {
    let mut files = Vec::new();
    for dir in dirs {
        debt_sources(dir, &mut files);
    }
    assert!(files.len() > 100, "found {} source files", files.len());
    let (mut over, mut under) = (Vec::new(), Vec::new());
    for (what, pattern, budget) in BUDGETS {
        let pattern = regex::Regex::new(pattern).unwrap();
        let count: usize = files.iter().map(|(_, text)| pattern.find_iter(text).count()).sum();
        if count > *budget {
            let mut by_file: Vec<(usize, &str)> = files.iter().map(|(name, text)| (pattern.find_iter(text).count(), name.as_str())).filter(|(n, _)| *n > 0).collect();
            by_file.sort_by(|a, b| b.0.cmp(&a.0));
            let worst: Vec<String> = by_file.iter().take(5).map(|(n, name)| format!("{} {n}", name.rsplit("/src/").next().unwrap_or(name))).collect();
            over.push(format!("{what}: {count} > budget {budget} ({})", worst.join(", ")));
        } else if count < *budget {
            under.push(format!("{what}: {count}, under budget {budget}: lower it in src/design_debt_rules.rs"));
        }
    }
    (over, under)
}
