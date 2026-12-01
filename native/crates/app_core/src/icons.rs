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
//!   (`archive/electron/scripts/native-editor/capture-electron-icons.mjs`; native/README.md,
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

/// Lucide icons at stroke 3 instead of 1.7, for marks drawn small on a
/// fill: `ui::Checkbox`'s tick (T3 Code's checkbox draws Lucide's check at
/// stroke 3; at 1.7 the 11 px tick was under 1 px wide, November 4, 2026).
pub const BOLD: &str = "bold-icons/";

/// The Lucide icon `name` filled with its colour (`fill: currentColor`, as
/// the Tasks applet's priority flags are).
pub fn filled_path(name: &str) -> SharedString {
    SharedString::from(format!("{FILLED}{name}.svg"))
}

const FILLED: &str = "filled-icons/";

/// Provider marks from T3 Code (apps/web/src/components/Icons.tsx, upstream
/// 5cc99e1, MIT), as the Electron chat draws them: OpenAI for Codex,
/// Claude's spark in its own colour. Served by [`Assets`] under
/// `provider-icons/` (the chat's model picker draws them).
pub const OPENAI_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="100 100 411 411"><path fill="#000" fill-rule="evenodd" clip-rule="evenodd" d="M252.794 108.802C289.191 99.0484 326.265 110.305 351.148 135.135C385.113 126.072 422.85 134.862 449.492 161.505C476.136 188.149 484.925 225.888 475.862 259.85V259.854C500.696 284.735 511.95 321.81 502.198 358.207C492.447 394.602 464.161 421.084 430.215 430.217C421.083 464.162 394.603 492.448 358.206 502.199C321.812 511.951 284.734 500.693 259.852 475.864C225.887 484.927 188.15 476.137 161.507 449.495C134.864 422.851 126.073 385.111 135.136 351.149C110.304 326.266 99.0496 289.192 108.801 252.795C118.552 216.4 146.84 189.918 180.784 180.785C189.917 146.841 216.396 118.553 252.794 108.802ZM374.292 407.145C374.292 411.271 372.092 415.086 368.517 417.148L283.723 466.102C302.487 480.585 327.555 486.459 352.217 479.852C386.997 470.532 410.068 439.312 410.555 405.006V317.717C410.555 315.08 409.125 312.621 406.843 311.303L374.292 292.509V407.145ZM251.868 415.897C248.296 417.959 243.893 417.959 240.317 415.897L155.526 366.942C152.366 390.436 159.811 415.08 177.866 433.136H177.863C203.325 458.594 241.896 462.962 271.85 446.232L347.449 402.586C349.735 401.268 351.148 398.8 351.148 396.163V358.579L251.868 415.897ZM368.602 220.628C366.319 219.309 363.474 219.318 361.191 220.637L328.641 239.431L427.921 296.749C431.496 298.811 433.697 302.627 433.697 306.752V404.661C455.622 395.654 473.244 376.881 479.851 352.218C489.169 317.442 473.668 281.85 444.201 264.274L368.602 220.628ZM177.303 206.34C155.377 215.348 137.756 234.122 131.148 258.783C121.832 293.561 137.331 329.153 166.799 346.727L242.398 390.373C244.68 391.692 247.525 391.684 249.807 390.366L282.357 371.572L183.078 314.253C179.504 312.189 177.303 308.375 177.303 304.251V206.34ZM259.849 279.145V331.858L305.5 358.213L351.15 331.858V279.145L305.5 252.789L259.849 279.145ZM327.276 144.9C308.512 130.418 283.445 124.543 258.782 131.15C224.002 140.471 200.931 171.691 200.445 205.995V293.286C200.445 295.923 201.875 298.381 204.158 299.7L236.707 318.493V203.856C236.707 199.731 238.909 195.916 242.483 193.853L327.276 144.9ZM433.137 177.867C407.675 152.407 369.103 148.038 339.149 164.769L263.55 208.415C261.265 209.734 259.852 212.202 259.852 214.838V252.423L359.132 195.105C362.703 193.041 367.108 193.041 370.682 195.105L455.473 244.06C458.635 220.567 451.189 195.922 433.135 177.867H433.137Z"/></svg>"##;
pub const CLAUDE_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 257"><path fill="#000" d="m50.228 170.321 50.357-28.257.843-2.463-.843-1.361h-2.462l-8.426-.518-28.775-.778-24.952-1.037-24.175-1.296-6.092-1.297L0 125.796l.583-3.759 5.12-3.434 7.324.648 16.202 1.101 24.304 1.685 17.629 1.037 26.118 2.722h4.148l.583-1.685-1.426-1.037-1.101-1.037-25.147-17.045-27.22-18.017-14.258-10.37-7.713-5.25-3.888-4.925-1.685-10.758 7-7.713 9.397.649 2.398.648 9.527 7.323 20.35 15.75L94.817 91.9l3.889 3.24 1.555-1.102.195-.777-1.75-2.917-14.453-26.118-15.425-26.572-6.87-11.018-1.814-6.61c-.648-2.723-1.102-4.991-1.102-7.778l7.972-10.823L71.42 0 82.05 1.426l4.472 3.888 6.61 15.101 10.694 23.786 16.591 32.34 4.861 9.592 2.592 8.879.973 2.722h1.685v-1.556l1.36-18.211 2.528-22.36 2.463-28.776.843-8.1 4.018-9.722 7.971-5.25 6.222 2.981 5.12 7.324-.713 4.73-3.046 19.768-5.962 30.98-3.889 20.739h2.268l2.593-2.593 10.499-13.934 17.628-22.036 7.778-8.749 9.073-9.657 5.833-4.601h11.018l8.1 12.055-3.628 12.443-11.342 14.388-9.398 12.184-13.48 18.147-8.426 14.518.778 1.166 2.01-.194 30.46-6.481 16.462-2.982 19.637-3.37 8.88 4.148.971 4.213-3.5 8.62-20.998 5.184-24.628 4.926-36.682 8.685-.454.324.519.648 16.526 1.555 7.065.389h17.304l32.21 2.398 8.426 5.574 5.055 6.805-.843 5.184-12.962 6.611-17.498-4.148-40.83-9.721-14-3.5h-1.944v1.167l11.666 11.406 21.387 19.314 26.767 24.887 1.36 6.157-3.434 4.86-3.63-.518-23.526-17.693-9.073-7.972-20.545-17.304h-1.36v1.814l4.73 6.935 25.017 37.59 1.296 11.536-1.814 3.76-6.481 2.268-7.13-1.297-14.647-20.544-15.1-23.138-12.185-20.739-1.49.843-7.194 77.448-3.37 3.953-7.778 2.981-6.48-4.925-3.436-7.972 3.435-15.749 4.148-20.544 3.37-16.333 3.046-20.285 1.815-6.74-.13-.454-1.49.194-15.295 20.999-23.267 31.433-18.406 19.702-4.407 1.75-7.648-3.954.713-7.064 4.277-6.286 25.47-32.405 15.36-20.092 9.917-11.6-.065-1.686h-.583L44.07 198.125l-12.055 1.555-5.185-4.86.648-7.972 2.463-2.593 20.35-13.999-.064.065Z"/></svg>"##;

/// OpenCode's mark (T3 Code's `openCodeClient` icon, d897d3f3f, MIT): a
/// frame with a filled lower half, drawn in the text's colour.
pub const OPENCODE_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 40"><path fill="#000" fill-opacity="0.35" d="M24 32H8V16H24V32Z"/><path fill="#000" d="M24 8H8V32H24V8ZM32 40H0V0H32V40Z"/></svg>"##;

/// Antigravity's arch (the silhouette of the mark T3 Code shows, from
/// lobe-icons' `antigravity.svg`, MIT, f10e1eb), drawn in the text's colour.
pub const ANTIGRAVITY_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#000" d="M21.751 22.607c1.34 1.005 3.35.335 1.508-1.508C17.73 15.74 18.904 1 12.037 1 5.17 1 6.342 15.74.815 21.1c-2.01 2.009.167 2.511 1.507 1.506 5.192-3.517 4.857-9.714 9.715-9.714 4.857 0 4.522 6.197 9.714 9.715z"/></svg>"##;

/// The asset [`Assets`] serves for `provider-icons/<name>.svg`.
pub fn provider_svg(name: &str) -> Option<&'static str> {
    match name {
        "codex.svg" => Some(OPENAI_SVG),
        "claude.svg" => Some(CLAUDE_SVG),
        "opencode.svg" => Some(OPENCODE_SVG),
        "antigravity.svg" => Some(ANTIGRAVITY_SVG),
        _ => None,
    }
}

/// The app's assets: gpui-kit's (the whole Lucide set under `icons/`), with
/// Lucide's stroke at the Electron app's 1.7.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if let Some(name) = path.strip_prefix(BOLD) {
            let Some(bytes) = gpui_kit::assets::AllAssets.load(&format!("icons/{name}"))? else { return Ok(None) };
            let svg = String::from_utf8_lossy(&bytes).replace("stroke-width=\"2\"", "stroke-width=\"3\"");
            return Ok(Some(Cow::Owned(svg.into_bytes())));
        }
        if let Some(name) = path.strip_prefix(CHROMIUM) {
            return gpui_kit::assets::AllAssets.load(&format!("icons/{name}"));
        }
        // The chat's provider marks (OpenAI for Codex, Claude's spark).
        if let Some(name) = path.strip_prefix("provider-icons/") {
            return Ok(provider_svg(name).map(|svg| Cow::Borrowed(svg.as_bytes())));
        }
        if let Some(name) = path.strip_prefix(FILLED) {
            let Some(bytes) = gpui_kit::assets::AllAssets.load(&format!("icons/{name}"))? else { return Ok(None) };
            let svg = String::from_utf8_lossy(&bytes)
                .replace("stroke-width=\"2\"", "stroke-width=\"1.7\"")
                .replace("fill=\"none\"", "fill=\"currentColor\"");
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

    /// Every icon named by a literal in the source of every crate (`Icon::new("…")`, `.icon("…")`, `leading_icon("…")`, …) exists.
    #[test]
    fn named_icons_exist() {
        fn sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() && !path.ends_with("target") {
                    sources(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push(path);
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = Vec::new();
        // Every crate's source (the app's are split into several, and the design system's).
        sources(&root.join(".."), &mut files);
        let calls =
            ["Icon::new(\"", "Icon::filled(\"", ".icon(\"", "icon_only(\"", "leading_icon(\"", "trailing_icon(\"", "IconTile::new(\""];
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
