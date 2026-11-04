//! How panes look over what is behind them (October 25, 2026; Macklin:
//! "per-pane opacity … the default opacity of all panes (the whole app) …
//! blurring the same really nice kind of blur that the newest compositors
//! support for linux").
//!
//! App-wide: the default opacity of every pane and of the app's chrome,
//! another for floating panes, and
//! the blur behind translucent panes with Hyprland's controls (strength,
//! vibrancy, brightness, contrast, noise). Linux compositors blur with dual
//! Kawase, a fast approximation of a Gaussian, then correct colour and add
//! noise against banding (KWin's Better Blur DX, Hyprland). On macOS only
//! the window server sees what is behind the window, so the blur is its own
//! (Core Animation's backdrop, a true Gaussian) with the same corrections
//! (`crate::backdrop`); Macklin chose that over our own shader with screen
//! capture. A pane's own opacity is kept with the layout
//! (`Layout::opacity`); this is the default it overrides.
//!
//! Modal dialogs take the floating panes' opacity, blurred beneath as a
//! floating pane is (`ui::dialog`, `workspace::render`).
//!
//! Saved in the profile's settings (`browsing::store`), as `look-*` keys.

use std::cell::{Cell, RefCell};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// Every pane's opacity unless it has its own, and the chrome's.
    pub opacity: f32,
    /// Every floating pane's opacity unless it has its own.
    pub float_opacity: f32,
    pub blur: bool,
    /// The blur's radius in points.
    pub strength: f32,
    /// Saturation of what shows through (1 leaves it).
    pub vibrancy: f32,
    /// Added to its brightness (0 leaves it).
    pub brightness: f32,
    /// Its contrast (1 leaves it).
    pub contrast: f32,
    /// Grain over the blur, against banding (0 for none).
    pub noise: f32,
}

impl Default for Look {
    fn default() -> Self {
        Look { opacity: 1., float_opacity: 1., blur: true, strength: 20., vibrancy: 1.4, brightness: 0., contrast: 1., noise: 0.02 }
    }
}

/// Each setting's range, for the sliders and for reading saved values.
pub const OPACITY: (f32, f32) = (0.2, 1.);
pub const STRENGTH: (f32, f32) = (0., 60.);
pub const VIBRANCY: (f32, f32) = (0., 2.);
pub const BRIGHTNESS: (f32, f32) = (-0.5, 0.5);
pub const CONTRAST: (f32, f32) = (0.5, 1.5);
pub const NOISE: (f32, f32) = (0., 0.15);

thread_local! {
    static CURRENT: RefCell<Option<Look>> = const { RefCell::new(None) };
    static GENERATION: Cell<u64> = const { Cell::new(0) };
}

fn read(key: &str, range: (f32, f32), fallback: f32) -> f32 {
    crate::app_store::store()
        .setting(key)
        .ok()
        .flatten()
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .map_or(fallback, |v| v.clamp(range.0, range.1))
}

/// The app-wide look (read once, then kept).
pub fn current() -> Look {
    CURRENT.with(|current| {
        *current.borrow_mut().get_or_insert_with(|| {
            let d = Look::default();
            let look = Look {
                opacity: read("look-opacity", OPACITY, d.opacity),
                float_opacity: read("look-float-opacity", OPACITY, d.float_opacity),
                blur: crate::app_store::store().setting("look-blur").ok().flatten().map_or(d.blur, |v| v == "on"),
                strength: read("look-blur-strength", STRENGTH, d.strength),
                vibrancy: read("look-blur-vibrancy", VIBRANCY, d.vibrancy),
                brightness: read("look-blur-brightness", BRIGHTNESS, d.brightness),
                contrast: read("look-blur-contrast", CONTRAST, d.contrast),
                noise: read("look-blur-noise", NOISE, d.noise),
            };
            ::ui::set_dialog_opacity(look.float_opacity);
            look
        })
    })
}

/// Changes the look; `save` writes it (a slider saves once released).
pub fn set(look: Look, save: bool) {
    CURRENT.with(|current| *current.borrow_mut() = Some(look));
    // Modal dialogs take the floating panes' opacity (`ui::dialog`).
    ::ui::set_dialog_opacity(look.float_opacity);
    GENERATION.with(|g| g.set(g.get() + 1));
    if save {
        let store = crate::app_store::store();
        let pairs = [
            ("look-opacity", look.opacity.to_string()),
            ("look-float-opacity", look.float_opacity.to_string()),
            ("look-blur", if look.blur { "on" } else { "off" }.to_owned()),
            ("look-blur-strength", look.strength.to_string()),
            ("look-blur-vibrancy", look.vibrancy.to_string()),
            ("look-blur-brightness", look.brightness.to_string()),
            ("look-blur-contrast", look.contrast.to_string()),
            ("look-blur-noise", look.noise.to_string()),
        ];
        for (key, value) in pairs {
            if let Err(error) = store.set_setting(key, &value) {
                log::warn!("look: {error}");
            }
        }
    }
}

/// Bumped on every change, so the backdrops re-apply only then.
pub fn generation() -> u64 {
    GENERATION.with(Cell::get)
}
