//! Icons, as the Electron app draws them: Lucide (ISC) at one stroke width,
//! in a handful of sizes, inside a handful of button boxes.
//!
//! - **Stroke:** `src/styles.css` gives every `svg` `stroke-width: 1.7`,
//!   which overrides the `stroke-width="2"` Lucide writes. [`Assets`] does
//!   the same to every `icons/*.svg`, gpui-component's own icons included
//!   (menu check marks, chevrons, inputs). The width is in the icon's 24-unit
//!   viewBox, so it scales with the icon, as in the browser: a 14 px icon's
//!   strokes are 1 px, a 16 px icon's 1.13 px.
//! - **Sizes:** the global rule draws every icon at 16 px; Lucide's `size`
//!   props don't change that (CSS overrides the attributes). Only the
//!   per-component rules below do. The constants name those rules; the
//!   values were measured in the running Electron app
//!   (`scripts/native-editor/capture-electron-icons.mjs`; native/README.md,
//!   Icons).
//! - **Buttons:** gpui-component's `Button` sizes its icon from its own size
//!   (three quarters of an explicit size), so icon buttons here go through
//!   [`button`], which sets both.

use std::borrow::Cow;

use gpui_kit::*;

/// `svg` in src/styles.css: the default (ribbon, explorer toolbar and rows,
/// Settings, Properties' controls, mention headers, the block chooser, block
/// embeds' source link).
pub const DEFAULT: f32 = 16.;
/// `--pane-icon-size`: tab icons, the pane header's buttons and the note
/// header's ⋯ (`.editor-actions svg`).
pub const PANE: f32 = 15.;
/// `.note-navigation svg`, menu rows (`.explorer-menu svg`), table tools,
/// the mentions filter, fold chevrons and focus crumbs.
pub const NAV: f32 = 14.;
/// `.tab-close svg` and menu submenu chevrons (`.menu-chevron`).
pub const CLOSE: f32 = 13.;
/// Chips' remove buttons (`.property-chip button svg`), the tab list's close
/// buttons and tag counts.
pub const CHIP: f32 = 12.;
/// A narrow (icon-only) tab's close badge.
pub const BADGE: f32 = 10.;
/// Property type icons (`.property-name svg`).
pub const PROPERTY: f32 = 17.;
/// Callout icons and their fold chevron.
pub const CALLOUT: f32 = 18.;

/// Button boxes around icons, as `[width, height]`.
pub mod boxes {
    /// `.ribbon-item`'s `.icon-button`.
    pub const RIBBON: [f32; 2] = [34., 32.];
    /// `button.icon-button`: the right pane toggle, Settings' close,
    /// Properties' source button, mention headers' buttons.
    pub const ICON_BUTTON: f32 = 30.;
    /// `--pane-control-size`: the pane header's buttons.
    pub const PANE_CONTROL: f32 = 28.;
    /// The explorer toolbar's buttons.
    pub const EXPLORER_TOOL: f32 = 27.;
    /// The note header's ⋯ (`.editor-actions .icon-button`).
    pub const NOTE_ACTIONS: f32 = 26.;
    /// The note header's back and forward (`.note-navigation .icon-button`).
    pub const NOTE_NAV: f32 = 24.;
}

/// The asset path of the Lucide icon `name`.
pub fn path(name: &str) -> SharedString {
    SharedString::from(format!("icons/{name}.svg"))
}

/// The Lucide icon `name` at Lucide's own stroke width (2), for the few
/// places that imitate Chromium's controls rather than an Electron `svg`
/// (a checkbox's tick, a date field's calendar button).
pub fn chromium_path(name: &str) -> SharedString {
    SharedString::from(format!("{CHROMIUM}{name}.svg"))
}

const CHROMIUM: &str = "chromium-icons/";

/// The Lucide icon `name` filled with its colour (`fill: currentColor`, as
/// the Tasks applet's priority flags are).
pub fn filled_path(name: &str) -> SharedString {
    SharedString::from(format!("{FILLED}{name}.svg"))
}

const FILLED: &str = "filled-icons/";

/// The app's assets: gpui-kit's (the whole Lucide set under `icons/`), with
/// Lucide's stroke at the Electron app's 1.7.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if let Some(name) = path.strip_prefix(CHROMIUM) {
            return gpui_kit::assets::AllAssets.load(&format!("icons/{name}"));
        }
        // The chat's provider marks (OpenAI for Codex, Claude's spark).
        if let Some(name) = path.strip_prefix("provider-icons/") {
            return Ok(crate::chat::model_picker::provider_svg(name).map(|svg| Cow::Borrowed(svg.as_bytes())));
        }
        if let Some(name) = path.strip_prefix(FILLED) {
            let Some(bytes) = gpui_kit::assets::AllAssets.load(&format!("icons/{name}"))? else { return Ok(None) };
            let svg = String::from_utf8_lossy(&bytes).replace("stroke-width=\"2\"", "stroke-width=\"1.7\"").replace("fill=\"none\"", "fill=\"currentColor\"");
            return Ok(Some(Cow::Owned(svg.into_bytes())));
        }
        let Some(bytes) = gpui_kit::assets::AllAssets.load(path)? else {
            return Ok(None);
        };
        if path.starts_with("icons/") && path.ends_with(".svg") {
            let svg = String::from_utf8_lossy(&bytes).replace("stroke-width=\"2\"", "stroke-width=\"1.7\"");
            return Ok(Some(Cow::Owned(svg.into_bytes())));
        }
        Ok(Some(bytes))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        gpui_kit::assets::AllAssets.list(path)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would replace the standard one.
    use super::{Assets, chromium_path};
    use gpui_kit::AssetSource as _;

    #[test]
    fn lucide_strokes_are_thinned() {
        let bytes = Assets.load("icons/x.svg").unwrap().expect("x.svg");
        let svg = String::from_utf8_lossy(&bytes);
        assert!(svg.contains("stroke-width=\"1.7\""), "{svg}");
        assert!(!svg.contains("stroke-width=\"2\""), "{svg}");
        let bytes = Assets.load(&chromium_path("check")).unwrap().expect("check.svg");
        assert!(String::from_utf8_lossy(&bytes).contains("stroke-width=\"2\""));
    }

    /// A name missing from the Lucide set draws nothing, silently (Lucide
    /// renames icons: `history` is now `rotate-ccw-clock`, `trash-2` is
    /// `trash`), so the launcher's and the tool tabs' names are checked.
    #[test]
    fn applet_and_tool_icons_exist() {
        let names = crate::launcher::applets::APPLETS.iter().map(|applet| applet.icon).chain(crate::tools::KINDS.iter().map(|(_, icon)| *icon));
        for name in names {
            assert!(Assets.load(&super::path(name)).unwrap().is_some(), "no Lucide icon named {name:?}");
        }
    }

    /// Every icon named by a literal in the app's and the design system's
    /// source (`Icon::new("…")`, `.icon("…")`, `leading_icon("…")`, …) exists.
    #[test]
    fn named_icons_exist() {
        fn sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    sources(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push(path);
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = Vec::new();
        sources(&root.join("src"), &mut files);
        sources(&root.join("../ui/src"), &mut files);
        let calls = ["Icon::new(\"", "Icon::filled(\"", ".icon(\"", "icon_only(\"", "leading_icon(\"", "trailing_icon(\"", "IconTile::new(\""];
        let mut missing = Vec::new();
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            for call in calls {
                for (at, _) in text.match_indices(call) {
                    let rest = &text[at + call.len()..];
                    let Some(end) = rest.find('"') else { continue };
                    let name = &rest[..end];
                    let valid = !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
                    if valid && Assets.load(&super::path(name)).ok().flatten().is_none() {
                        missing.push(format!("{name} ({})", file.display()));
                    }
                }
            }
        }
        assert!(missing.is_empty(), "no Lucide icon named: {missing:?}");
    }
}
