//! The theme: the semantic colours every component reads, as a gpui global.
//!
//! Components never read a palette directly. The app maps its palette (the
//! vault's theme, `crate::appearance` in the app) to [`Colors`] in one place
//! and installs it with [`set_theme`]; a change redraws every window, and
//! each component reads [`theme`] again as it renders.

use gpui_kit::{App, Global, Hsla, SharedString, hsla};

/// The interface's colour roles (docs/design-system.md, Tokens → Colour).
///
/// Content colours (note typography, syntax) aren't here: they belong to the
/// documents, not the interface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colors {
    /// The window, and the outer surface of dialogs.
    pub background: Hsla,
    /// Panes, popovers, menus and cards.
    pub surface: Hsla,
    /// Sidebars, tab strips and wells: a step below `surface`.
    pub surface_sunken: Hsla,
    pub foreground: Hsla,
    /// Secondary text, and icons at rest.
    pub muted_foreground: Hsla,
    /// Dividers and the edges of cards and popovers.
    pub border: Hsla,
    /// The outlines of controls: fields, selects, outline buttons, checkboxes.
    pub input: Hsla,
    /// A ghost control under the pointer.
    pub hover: Hsla,
    pub hover_foreground: Hsla,
    /// A list row under the pointer.
    pub list_hover: Hsla,
    pub list_hover_foreground: Hsla,
    /// Checked controls, the current item, focus.
    pub accent: Hsla,
    /// A tint of `accent`, behind current rows and soft badges.
    pub accent_soft: Hsla,
    pub accent_hover: Hsla,
    /// Text and icons drawn on `accent`.
    pub accent_foreground: Hsla,
    /// The primary button.
    pub primary: Hsla,
    pub primary_hover: Hsla,
    pub primary_foreground: Hsla,
    /// A selected toolbar item or segment.
    pub selected: Hsla,
    pub selected_foreground: Hsla,
    /// Focus rings.
    pub ring: Hsla,
    pub danger: Hsla,
    pub success: Hsla,
    pub warning: Hsla,
    /// Selected text.
    pub selection: Hsla,
    pub scrollbar: Hsla,
    /// Links in interface text.
    pub link: Hsla,
    pub link_hover: Hsla,
    /// A tint behind links (a hovered link chip, a link's row).
    pub link_soft: Hsla,
    /// The faintest hover, for large areas (cards, whole rows of a grid).
    pub quiet_hover: Hsla,
    /// A toolbar control under the pointer, and its text.
    pub tool_hover: Hsla,
    pub tool_hover_foreground: Hsla,
    /// The current tab in a tab strip, and its text.
    pub tab_active: Hsla,
    pub tab_active_foreground: Hsla,
    /// A tab under the pointer, and its text.
    pub tab_hover: Hsla,
    pub tab_hover_foreground: Hsla,
    /// Where a drag would drop.
    pub drop_target: Hsla,
    /// Informational accents (a third priority, info notices).
    pub info: Hsla,
    /// A warning notice's fill and edge.
    pub warning_surface: Hsla,
    pub warning_border: Hsla,
    /// Text over `selection`.
    pub selection_foreground: Hsla,
    /// Documents shown inside the interface (a note's page, a book's
    /// page, a code editor), so chrome around them can match: the page,
    /// its text, muted text and links.
    pub document: Hsla,
    pub document_foreground: Hsla,
    pub document_muted: Hsla,
    pub document_secondary: Hsla,
    pub document_code: Hsla,
    pub document_link: Hsla,
}

impl Colors {
    /// `danger` as a tint, behind danger badges and invalid fields' rings.
    pub fn danger_soft(&self) -> Hsla {
        self.danger.opacity(0.16)
    }

    pub fn success_soft(&self) -> Hsla {
        self.success.opacity(0.16)
    }

    pub fn warning_soft(&self) -> Hsla {
        self.warning.opacity(0.16)
    }

    /// The scrim behind modal dialogs, palettes and pickers (every theme).
    pub fn backdrop(&self) -> Hsla {
        gpui_kit::hsla(0., 0., 0., 0.45)
    }

    /// A search match marked in text (results, previews).
    pub fn match_highlight(&self) -> Hsla {
        self.warning.opacity(0.24)
    }

    /// Every role, by its field name, with what it's for, in the order the
    /// gallery shows them.
    pub fn roles(&self) -> Vec<(&'static str, Hsla, &'static str)> {
        vec![
            ("background", self.background, "The window and dialogs' outer surface"),
            ("surface", self.surface, "Panes, popovers, menus, cards"),
            ("surface_sunken", self.surface_sunken, "Sidebars, tab strips, wells"),
            ("foreground", self.foreground, "Text"),
            ("muted_foreground", self.muted_foreground, "Secondary text, icons at rest"),
            ("border", self.border, "Dividers, card edges"),
            ("input", self.input, "Control outlines"),
            ("hover", self.hover, "A ghost control under the pointer"),
            ("hover_foreground", self.hover_foreground, "Its text"),
            ("list_hover", self.list_hover, "A row under the pointer"),
            ("list_hover_foreground", self.list_hover_foreground, "Its text"),
            ("accent", self.accent, "Checked controls, the current item"),
            ("accent_soft", self.accent_soft, "Behind current rows, soft badges"),
            ("accent_hover", self.accent_hover, "Accent under the pointer"),
            ("accent_foreground", self.accent_foreground, "Text on accent"),
            ("primary", self.primary, "The primary button"),
            ("primary_hover", self.primary_hover, "It under the pointer"),
            ("primary_foreground", self.primary_foreground, "Its text"),
            ("selected", self.selected, "A selected toolbar item or tab"),
            ("selected_foreground", self.selected_foreground, "Its text"),
            ("ring", self.ring, "Focus rings"),
            ("danger", self.danger, "Destructive actions, errors"),
            ("success", self.success, "Success"),
            ("warning", self.warning, "Warnings"),
            ("selection", self.selection, "Selected text"),
            ("scrollbar", self.scrollbar, "Scrollbar thumbs"),
            ("link", self.link, "Links in interface text"),
            ("link_hover", self.link_hover, "A link under the pointer"),
            ("link_soft", self.link_soft, "A tint behind links"),
            ("quiet_hover", self.quiet_hover, "The faintest hover, for large areas"),
            ("tool_hover", self.tool_hover, "A toolbar control under the pointer"),
            ("tool_hover_foreground", self.tool_hover_foreground, "Its text"),
            ("tab_active", self.tab_active, "The current tab in a strip"),
            ("tab_active_foreground", self.tab_active_foreground, "Its text"),
            ("tab_hover", self.tab_hover, "A tab under the pointer"),
            ("tab_hover_foreground", self.tab_hover_foreground, "Its text"),
            ("drop_target", self.drop_target, "Where a drag would drop"),
            ("info", self.info, "Informational accents"),
            ("warning_surface", self.warning_surface, "A warning notice's fill"),
            ("warning_border", self.warning_border, "Its edge"),
            ("selection_foreground", self.selection_foreground, "Text over the selection"),
            ("document", self.document, "A document's page shown in the interface"),
            ("document_foreground", self.document_foreground, "Its text"),
            ("document_muted", self.document_muted, "Its muted text"),
            ("document_secondary", self.document_secondary, "Its secondary text: property names, captions"),
            ("document_code", self.document_code, "Its code and inline-control surface"),
            ("document_link", self.document_link, "Its links"),
            ("danger_soft()", self.danger_soft(), "Derived: danger tint"),
            ("success_soft()", self.success_soft(), "Derived: success tint"),
            ("pressed()", self.pressed(), "Derived: a pressed ghost control"),
        ]
    }

    /// The dark stage photos and video sit on, in every theme (a lightbox,
    /// a media viewer): graphite neutrals with this theme's accent and
    /// status colours. Draw its controls in a [`themed`](crate::themed) scope.
    pub fn media(&self) -> Colors {
        Colors {
            background: hsla(240. / 360., 0.1, 0.045, 1.),
            accent: self.accent,
            accent_soft: self.accent.opacity(0.18),
            accent_hover: self.accent_hover,
            accent_foreground: self.accent_foreground,
            primary: self.primary,
            primary_hover: self.primary_hover,
            primary_foreground: self.primary_foreground,
            ring: self.ring,
            link: self.link,
            link_hover: self.link_hover,
            danger: self.danger,
            success: self.success,
            warning: self.warning,
            ..Colors::default()
        }
    }

    // The floating material: every surface that floats over the panes
    // (menus, dropdowns, popovers, tooltips, toasts, dialogs, the palette,
    // the launcher, pickers) takes these four, and nothing else, so none
    // has to guess (Macklin, October 29, 2026: "standardize all these
    // colors/systems so we don't have to guess in the future"). Each comes
    // from the theme's own colours. At the floating panes' opacity they draw
    // as one image over a blur, with no drop shadow (`floating`,
    // `ui::dialog`); see docs/design-system.md → Floating surfaces.

    /// The fill: halfway between the sunken surface lifted by a touch of
    /// the text colour and the window's background, so a floating panel is
    /// as deep as the window behind it. The launcher's look, which until
    /// October 29, 2026 came from its dialog's shadow showing through it
    /// (Macklin: the launcher "has such a darker background than the
    /// search").
    pub fn floating(&self) -> Hsla {
        mix(mix(self.surface_sunken, self.foreground, 0.035), self.background, 0.5)
    }

    /// A floating panel's edge.
    pub fn floating_edge(&self) -> Hsla {
        self.foreground.opacity(crate::tint::alpha(self, 0.1, 0.09))
    }

    /// A row or control under the pointer on a floating surface: the text
    /// colour over the fill, so it always reads lighter than the panel
    /// (the theme's `hover` is a solid colour that can sit darker than the
    /// fill, which left menus' highlights dark and faint under
    /// translucency).
    pub fn floating_hover(&self) -> Hsla {
        self.foreground.opacity(crate::tint::alpha(self, 0.06, 0.075))
    }

    /// The chosen row (the keys' selection, the current item, a pressed
    /// chip) on a floating surface: `floating_hover`, a step stronger.
    pub fn floating_selected(&self) -> Hsla {
        self.foreground.opacity(crate::tint::alpha(self, 0.1, 0.12))
    }

    /// These colours inside a floating surface: the hovers are the floating
    /// material's, so every component drawn in a menu, popover or dialog
    /// (ghost buttons, list items, menu rows) lights the same way
    /// (`ui::themed`, applied by `Panel`, `popover_anchored` and dialogs).
    pub fn floating_scope(&self) -> Colors {
        Colors {
            hover: self.floating_hover(),
            hover_foreground: self.foreground,
            list_hover: self.floating_hover(),
            list_hover_foreground: self.foreground,
            ..*self
        }
    }

    /// A pressed ghost control: `hover`, a step stronger.
    pub fn pressed(&self) -> Hsla {
        mix(self.hover, self.foreground, 0.06)
    }
}

impl Default for Colors {
    /// A neutral graphite dark theme, for code that runs before the app
    /// installs its own (and for the crate's tests).
    fn default() -> Self {
        let accent = hsla(213. / 360., 0.85, 0.72, 1.);
        Colors {
            background: hsla(0., 0., 0.105, 1.),
            surface: hsla(0., 0., 0.13, 1.),
            surface_sunken: hsla(0., 0., 0.115, 1.),
            foreground: hsla(0., 0., 0.88, 1.),
            muted_foreground: hsla(0., 0., 0.6, 1.),
            border: hsla(0., 0., 1., 0.09),
            input: hsla(0., 0., 1., 0.14),
            hover: hsla(0., 0., 1., 0.07),
            hover_foreground: hsla(0., 0., 0.95, 1.),
            list_hover: hsla(0., 0., 1., 0.06),
            list_hover_foreground: hsla(0., 0., 0.95, 1.),
            accent,
            accent_soft: accent.opacity(0.16),
            accent_hover: hsla(213. / 360., 0.85, 0.78, 1.),
            accent_foreground: hsla(220. / 360., 0.4, 0.1, 1.),
            primary: accent,
            primary_hover: hsla(213. / 360., 0.85, 0.78, 1.),
            primary_foreground: hsla(220. / 360., 0.4, 0.1, 1.),
            selected: hsla(0., 0., 1., 0.12),
            selected_foreground: hsla(0., 0., 0.97, 1.),
            ring: accent,
            danger: hsla(0., 0.75, 0.66, 1.),
            success: hsla(142. / 360., 0.5, 0.6, 1.),
            warning: hsla(38. / 360., 0.85, 0.62, 1.),
            selection: accent.opacity(0.3),
            scrollbar: hsla(0., 0., 1., 0.18),
            link: accent,
            link_hover: hsla(213. / 360., 0.85, 0.8, 1.),
            link_soft: accent.opacity(0.08),
            quiet_hover: hsla(0., 0., 1., 0.04),
            tool_hover: hsla(0., 0., 1., 0.07),
            tool_hover_foreground: hsla(0., 0., 0.95, 1.),
            tab_active: hsla(0., 0., 0.16, 1.),
            tab_active_foreground: hsla(0., 0., 0.95, 1.),
            tab_hover: hsla(0., 0., 1., 0.05),
            tab_hover_foreground: hsla(0., 0., 0.9, 1.),
            drop_target: accent.opacity(0.13),
            info: hsla(218. / 360., 0.83, 0.69, 1.),
            warning_surface: hsla(38. / 360., 0.85, 0.62, 0.1),
            warning_border: hsla(38. / 360., 0.85, 0.62, 0.35),
            selection_foreground: hsla(0., 0., 0.97, 1.),
            document: hsla(0., 0., 0.12, 1.),
            document_foreground: hsla(0., 0., 0.86, 1.),
            document_muted: hsla(0., 0., 0.58, 1.),
            document_secondary: hsla(0., 0., 0.68, 1.),
            document_code: hsla(0., 0., 0.16, 1.),
            document_link: accent,
        }
    }
}

/// `a` moved `amount` (0 to 1) of the way to `b`, in each channel, alpha
/// included, so translucent roles stay translucent.
pub fn mix(a: Hsla, b: Hsla, amount: f32) -> Hsla {
    let (a, b) = (a.to_rgb(), b.to_rgb());
    let lerp = |x: f32, y: f32| x + (y - x) * amount;
    gpui_kit::Rgba { r: lerp(a.r, b.r), g: lerp(a.g, b.g), b: lerp(a.b, b.b), a: lerp(a.a, b.a) }.into()
}

/// The installed theme.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    /// The theme's name, as its chooser shows it.
    pub name: SharedString,
    pub colors: Colors,
}

impl Default for Theme {
    fn default() -> Self {
        Theme { name: "Default".into(), colors: Colors::default() }
    }
}

impl Global for Theme {}

/// The installed theme, or the default before one is.
pub fn theme(cx: &App) -> &Theme {
    static DEFAULT: std::sync::OnceLock<Theme> = std::sync::OnceLock::new();
    cx.try_global::<Theme>().unwrap_or_else(|| DEFAULT.get_or_init(Theme::default))
}

/// The colours to draw with: a [`themed`](crate::themed) scope's while
/// one is drawing, else the installed theme's.
pub fn colors(cx: &App) -> &Colors {
    crate::scope::scoped().unwrap_or_else(|| &theme(cx).colors)
}

/// Installs `theme` and redraws every window if it changed.
pub fn set_theme(theme: Theme, cx: &mut App) {
    if cx.try_global::<Theme>() == Some(&theme) {
        return;
    }
    // gpui-component's menus and lists light their rows with these.
    gpui_kit::component::floating::set_row_colors(theme.colors.floating_hover(), theme.colors.floating_selected());
    cx.set_global(theme);
    cx.refresh_windows();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mix_moves_each_channel() {
        let black = hsla(0., 0., 0., 1.);
        let white = hsla(0., 0., 1., 0.);
        let half = mix(black, white, 0.5).to_rgb();
        assert!((half.r - 0.5).abs() < 1e-4 && (half.a - 0.5).abs() < 1e-4, "{half:?}");
        assert_eq!(mix(black, white, 0.).to_rgb(), black.to_rgb());
    }

    #[test]
    fn soft_tints_keep_the_hue() {
        let colors = Colors::default();
        let soft = colors.danger_soft();
        assert_eq!((soft.h, soft.s, soft.l), (colors.danger.h, colors.danger.s, colors.danger.l));
        assert!(soft.a < colors.danger.a);
    }
}
