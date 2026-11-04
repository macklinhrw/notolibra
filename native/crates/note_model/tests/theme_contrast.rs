//! Contrast of every built-in theme, over the surfaces the native app
//! draws, with the pairs and thresholds of `archive/electron/scripts/test-theme-contrast.mjs`
//! (docs/theme-contrast.md): 4.5:1 for text, 3:1 for focus rings, and the
//! application's 1.2:1 hover and 1.15:1 selection surface changes.
//!
//! The roles are the ones the native views paint with: the note and Markdown
//! source (`editor/theme.rs`), Linked and Unlinked mentions (`mentions.rs`),
//! the `[[`/`#` pickers and menus (`editor/completion.rs`), the note list and
//! pane chrome (`note_pane.rs`, `app_theme.rs`) and primary buttons.
//!
//! Only the user-pinned document colours have exceptions, each with the
//! Electron test's floor; an exception that stops failing must be deleted.

use note_model::palette::{Color, Palette, ThemeId, Var::*, contrast, mix};

struct Check {
    name: String,
    ratio: f32,
    min: f32,
}

/// The pinned upstream document roles (`pinned` in test-theme-contrast.mjs).
fn pinned(theme: ThemeId, name: &str) -> Option<f32> {
    match (theme, name) {
        (ThemeId::TokyoNight, "syntax muted" | "heading 6") => Some(4.18),
        (ThemeId::Gruvbox, "note link" | "syntax muted") => Some(4.01),
        (ThemeId::Solarized, "note link") => Some(4.07),
        (ThemeId::Solarized, "syntax muted") => Some(2.78),
        (ThemeId::Solarized, name) if name.starts_with("heading ") => Some(3.25),
        _ => None,
    }
}

fn checks(p: &Palette) -> Vec<Check> {
    let mut out = Vec::new();
    let mut pair = |name: &str, fg: Color, bg: Color, min: f32| {
        out.push(Check { name: name.to_owned(), ratio: contrast(fg, bg), min });
    };
    let surface = p[NoteSurface];
    let chrome = p[Sidebar];
    // Semantic document and chrome pairs (the `normal` state).
    pair("note prose", p[NoteText], surface, 4.5);
    pair("source text", p.editor_text(), surface, 4.5);
    pair("note link", p[NoteLink], surface, 4.5);
    pair("chrome text", p[Text], chrome, 4.5);
    pair("chrome secondary", p[Muted], chrome, 4.5);
    let selection = p[Selection].over(surface);
    pair("selected text", p.selection_text(), selection, 4.5);
    pair("selection visibility", p[Selection], surface, 1.15);
    pair("focus ring", p[Accent], surface, 3.);
    pair("chrome focus ring", p[Accent], chrome, 3.);
    pair("chrome hover", p[HoverText], p[Hover].over(chrome), 4.5);
    pair("selected control", p[Text], p[AccentSoft].over(chrome), 4.5);
    pair("primary button", p[AccentInk], p.button_background().over(chrome), 4.5);
    pair("primary button hover", p[AccentInk], p.button_hover().over(chrome), 4.5);
    pair("syntax muted", p[NoteMuted], surface, 4.5);
    for level in 1..=6 {
        pair(&format!("heading {level}"), p.heading(level), surface, 4.5);
    }
    if let Some(strong) = p.strong() {
        pair("bold text", strong, surface, 4.5);
    }
    if let Some(italic) = p.italic() {
        pair("italic text", italic, surface, 4.5);
    }
    // Mentions (`.linked-mentions`, where `--note-muted` is `--note-secondary`),
    // at rest and over a hovered row.
    let hovered = p[MentionHover].over(surface);
    let tint = mix(p[NoteLink], 0.2, Color::TRANSPARENT);
    for (state, bg) in [("", surface), (" hovered", hovered)] {
        pair(&format!("mention prose{state}"), p[MentionText], bg, 4.5);
        pair(&format!("mention context{state}"), p[NoteSecondary], bg, 4.5);
        pair(&format!("mention link{state}"), p[MentionLink], bg, 4.5);
        pair(&format!("matched link{state}"), p[MentionMatchText], tint.over(bg), 4.5);
    }
    pair("mention source", p[MentionLink], surface, 4.5);
    pair("mention folder and count", p[NoteSecondary], surface, 4.5);
    pair("mention placeholder", p[Muted], surface, 4.5);
    pair("mention hover visibility", p[MentionHover], surface, 1.2);
    // Pickers and menus on `--pane`: rows at rest, selected and hovered.
    let pane = p[Pane];
    pair("picker title", p[Text], pane, 4.5);
    pair("picker path", p[Muted], pane, 4.5);
    pair("picker tag", p[ToolActiveText], pane, 4.5);
    pair("picker selected", p[ToolActiveText], p[ToolActiveSurface].over(pane), 4.5);
    pair("picker hovered", p[ListHoverText], p[ListHover].over(pane), 4.5);
    pair("picker hover visibility", p[ListHover], pane, 1.2);
    pair("menu selected", p[Text], p[AccentSoft].over(pane), 4.5);
    // The note list (`.explorer` rows: list hover and tool selection).
    pair("list row", p[Text], chrome, 4.5);
    pair("list row hovered", p[ListHoverText], p[ListHover].over(chrome), 4.5);
    pair("list hover visibility", p[ListHover], chrome, 1.2);
    pair("list row selected", p[ToolActiveText], p[ToolActiveSurface].over(chrome), 4.5);
    out
}

#[test]
fn every_theme_meets_the_contrast_contract() {
    let mut failures = Vec::new();
    let mut report = Vec::new();
    for theme in ThemeId::ALL {
        let palette = Palette::new(theme);
        let checks = checks(&palette);
        let lowest = checks
            .iter()
            .filter(|c| c.min == 4.5 && pinned(theme, &c.name).is_none())
            .min_by(|a, b| a.ratio.total_cmp(&b.ratio))
            .map(|c| format!("{:.2}:1 ({})", c.ratio, c.name))
            .unwrap_or_default();
        let hover = checks.iter().filter(|c| c.min == 1.2).map(|c| c.ratio).fold(f32::INFINITY, f32::min);
        let focus = checks.iter().filter(|c| c.min == 3.).map(|c| c.ratio).fold(f32::INFINITY, f32::min);
        report.push(format!(
            "{:<14} {} checks; lowest text {lowest}, hover {hover:.2}:1, focus ring {focus:.2}:1",
            theme.id(),
            checks.len()
        ));
        // Inline code keeps the pinned upstream code colour; the Electron
        // test doesn't check it either. Reported, not asserted.
        let code = contrast(palette.code_text(), palette[NoteCode].over(palette[NoteSurface]));
        report.push(format!("  inline code {}: {code:.2}:1 (document syntax colour, unchecked)", theme.id()));
        for check in &checks {
            assert!(check.ratio.is_finite(), "{} {}", theme.id(), check.name);
            match pinned(theme, &check.name) {
                Some(_) if check.ratio >= check.min => {
                    failures.push(format!("{} {}: {:.2}:1 passes; delete its exception", theme.id(), check.name, check.ratio))
                }
                Some(floor) if check.ratio < floor => {
                    failures.push(format!("{} {}: {:.2}:1 below its pinned floor {floor}", theme.id(), check.name, check.ratio))
                }
                Some(_) => report.push(format!("  exception {} {}: {:.2}:1 (pinned document colour)", theme.id(), check.name, check.ratio)),
                None if check.ratio < check.min => {
                    failures.push(format!("{} {}: {:.2}:1 < {}", theme.id(), check.name, check.ratio, check.min))
                }
                None => {}
            }
        }
    }
    println!("{}", report.join("\n"));
    assert!(failures.is_empty(), "contrast failures:\n{}", failures.join("\n"));
}

/// The documented measurements of the pinned colours (docs/theme-contrast.md).
#[test]
fn pinned_colours_match_the_documented_ratios() {
    let ratio = |fg, bg| contrast(fg, bg) * 100.;
    let tokyo = Palette::new(ThemeId::TokyoNight);
    assert_eq!(ratio(tokyo[NoteMuted], tokyo[NoteSurface]).round(), 418.);
    let gruvbox = Palette::new(ThemeId::Gruvbox);
    assert_eq!(ratio(gruvbox[NoteLink], gruvbox[NoteSurface]).round(), 402.);
    let solarized = Palette::new(ThemeId::Solarized);
    assert_eq!(ratio(solarized[NoteLink], solarized[NoteSurface]).round(), 408.);
    assert_eq!(ratio(solarized[NoteMuted], solarized[NoteSurface]).round(), 279.);
    assert_eq!(ratio(solarized.heading(1), solarized[NoteSurface]).round(), 326.);
}
