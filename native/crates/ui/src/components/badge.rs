//! Badges (a status or count, not interactive) and chips (a value in a
//! list of values, optionally removable or clickable).

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::icon::Icon;
use crate::styled::StyledExt as _;
use crate::theme::Colors;
use crate::tokens::{FONT, IconSize, Size, Type, radius};

/// A badge's or chip's colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tone {
    #[default]
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
}

impl Tone {
    pub const ALL: [Tone; 5] = [Tone::Neutral, Tone::Accent, Tone::Success, Tone::Warning, Tone::Danger];

    pub fn name(self) -> &'static str {
        match self {
            Tone::Neutral => "Neutral",
            Tone::Accent => "Accent",
            Tone::Success => "Success",
            Tone::Warning => "Warning",
            Tone::Danger => "Danger",
        }
    }

    /// (fill, text) for a soft badge.
    pub fn soft(self, c: &Colors) -> (Hsla, Hsla) {
        match self {
            Tone::Neutral => (c.foreground.opacity(0.1), c.muted_foreground),
            Tone::Accent => (c.accent_soft, c.accent),
            Tone::Success => (c.success_soft(), c.success),
            Tone::Warning => (c.warning_soft(), c.warning),
            Tone::Danger => (c.danger_soft(), c.danger),
        }
    }

    /// (fill, text) for a solid badge.
    pub fn solid(self, c: &Colors) -> (Hsla, Hsla) {
        match self {
            Tone::Neutral => (crate::mix(c.foreground, c.background, 0.25), c.background),
            // The background as ink on every solid tone: the themes' light
            // tone colours read dark-on-light in all of them (Tokyo Night's
            // accent_foreground is white on a light blue, ≈2.5:1).
            Tone::Accent => (c.accent, c.background),
            Tone::Success => (c.success, c.background),
            Tone::Warning => (c.warning, c.background),
            Tone::Danger => (c.danger, c.background),
        }
    }
}

#[derive(IntoElement)]
pub struct Badge {
    text: SharedString,
    tone: Tone,
    solid: bool,
    outline: bool,
    dot: bool,
    count: bool,
    style: StyleRefinement,
}

impl Badge {
    /// A count on a corner (unread items, minutes left): a small solid
    /// pill, as wide as it is tall for one digit.
    pub fn count(text: impl Into<SharedString>) -> Badge {
        Badge {
            text: text.into(),
            tone: Tone::Danger,
            solid: true,
            outline: false,
            dot: false,
            count: true,
            style: StyleRefinement::default(),
        }
    }

    pub fn new(text: impl Into<SharedString>) -> Badge {
        Badge {
            text: text.into(),
            tone: Tone::Neutral,
            solid: false,
            outline: false,
            dot: false,
            count: false,
            style: StyleRefinement::default(),
        }
    }

    pub fn tone(mut self, tone: Tone) -> Badge {
        self.tone = tone;
        self
    }

    /// Filled with the tone (counts that need attention).
    pub fn solid(mut self) -> Badge {
        self.solid = true;
        self
    }

    /// Only an outline in the tone.
    pub fn outline(mut self) -> Badge {
        self.outline = true;
        self
    }

    /// A dot in the tone before the text (statuses).
    pub fn dot(mut self) -> Badge {
        self.dot = true;
        self
    }
}

impl Styled for Badge {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Badge {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = crate::colors(cx);
        let (fill, text) = if self.solid { self.tone.solid(c) } else { self.tone.soft(c) };
        let dot_color = self.tone.solid(c).0;
        let badge = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(5.))
            .when(!self.count, |d| d.h(px(18.)).px(px(6.)).rounded(radius::SM).text_style(Type::Caption).font_weight(FontWeight::MEDIUM))
            .when(self.count, |d| {
                d.h(px(16.))
                    .min_w(px(16.))
                    .px(px(5.))
                    .rounded(radius::FULL)
                    .text_size(px(10.))
                    .line_height(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .font_family(FONT)
            .whitespace_nowrap()
            .text_color(text)
            // Every style has the 1 px edge (transparent unless outlined), so
            // soft, solid and outline badges with one label are one size.
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .when(!self.outline, |d| d.bg(fill))
            .when(self.outline, |d| d.border_color(text.opacity(0.6)))
            .when(self.dot, |d| d.child(div().size(px(6.)).rounded_full().bg(dot_color)))
            .child(self.text);
        gpui_kit::base::StyledExt::refine_style(badge, &self.style)
    }
}

type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A value among values: a tag, a property's entry, a filter.
#[derive(IntoElement)]
pub struct Chip {
    id: ElementId,
    text: SharedString,
    icon: Option<Icon>,
    tone: Tone,
    selected: bool,
    on_click: Option<Handler>,
    on_remove: Option<Handler>,
    force_hover: bool,
    force_focus: bool,
    disabled: bool,
    colors: Option<(Hsla, Hsla)>,
    size: Size,
    style: StyleRefinement,
}

impl Chip {
    pub fn new(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Chip {
        Chip {
            id: id.into(),
            text: text.into(),
            icon: None,
            tone: Tone::Neutral,
            selected: false,
            on_click: None,
            on_remove: None,
            force_hover: false,
            force_focus: false,
            disabled: false,
            colors: None,
            size: Size::Sm,
            style: StyleRefinement::default(),
        }
    }

    pub fn icon(mut self, name: &str) -> Chip {
        self.icon = Some(Icon::new(name));
        self
    }

    pub fn tone(mut self, tone: Tone) -> Chip {
        self.tone = tone;
        self
    }

    /// An active filter.
    /// Shown at the disabled opacity; clicks and × do nothing.
    pub fn disabled(mut self, disabled: bool) -> Chip {
        self.disabled = disabled;
        self
    }

    pub fn selected(mut self, selected: bool) -> Chip {
        self.selected = selected;
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Chip {
        self.on_click = Some(Rc::new(handler));
        self
    }

    /// An × that removes the chip.
    pub fn on_remove(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Chip {
        self.on_remove = Some(Rc::new(handler));
        self
    }

    /// Its own fill and text, for chips that take a surface's colours (a
    /// document's links) rather than a tone.
    pub fn colors(mut self, fill: Hsla, text: Hsla) -> Chip {
        self.colors = Some((fill, text));
        self
    }

    pub fn force_hover(mut self, hover: bool) -> Chip {
        self.force_hover = hover;
        self
    }

    /// Shows the keyboard-focus ring, for the gallery.
    pub fn force_focus(mut self, focus: bool) -> Chip {
        self.force_focus = focus;
        self
    }
}

impl Styled for Chip {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Chip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let neutral = self.tone == Tone::Neutral && self.colors.is_none();
        // Selected (an active filter) is a stronger accent step than the
        // Accent tone's tint, with an accent edge, so "on" never reads as a colour.
        let (fill, text) =
            if self.selected { (c.accent.opacity(0.26), crate::mix(c.accent, c.foreground, 0.35)) } else { self.tone.soft(&c) };
        let text = if neutral && !self.selected { c.foreground } else { text };
        let (fill, text) = self.colors.filter(|_| !self.selected).unwrap_or((fill, text));
        let (height, type_) = match self.size {
            Size::Xs => (px(20.), Type::Caption),
            Size::Sm => (px(24.), Type::Small),
            Size::Md => (px(24.), Type::Body),
            Size::Lg => (px(26.), Type::Large),
            Size::Xl => (px(28.), Type::Title),
        };
        // Neutral chips are a control's surface: a faint fill with a hairline
        // edge (T3 Code's outline toggles), both a step stronger on hover.
        let (fill, edge) = if self.selected {
            (fill, c.accent.opacity(0.55))
        } else if neutral {
            (c.foreground.opacity(0.06), c.foreground.opacity(0.1))
        } else {
            (fill, gpui_kit::transparent_black())
        };
        // Hover is one clear step up from rest (fill and edge), and a selected
        // chip's hover a step above selected, its edge at full accent.
        let (hover_fill, hover_edge) = if self.selected {
            (c.accent.opacity(0.4), c.accent.opacity(0.85))
        } else if neutral {
            (c.foreground.opacity(0.13), c.foreground.opacity(0.22))
        } else {
            (Hsla { a: (fill.a + 0.1).min(1.), ..fill }, edge)
        };
        let removable = self.on_remove.is_some();
        let (on_click, on_remove) = if self.disabled { (None, None) } else { (self.on_click, self.on_remove) };
        let clickable = on_click.is_some();
        let remove_id = crate::components::focus::child_id(&self.id, "remove");
        let focus = crate::components::focus::keyed(&self.id, window, cx);
        let ringed = clickable && crate::components::focus::visible(&focus, window);
        let chip = gpui_kit::base::Button::new(self.id)
            .track_focus(&focus)
            .tab_stop(clickable)
            .flex_none()
            .gap(px(4.))
            .h(height)
            .pl(px(8.))
            .pr(px(if removable { 4. } else { 8. }))
            .rounded(radius::FULL)
            .bg(if self.force_hover { hover_fill } else { fill })
            .border_1()
            .border_color(if self.force_hover { hover_edge } else { edge })
            .font_family(FONT)
            .text_style(type_)
            .text_color(text)
            .whitespace_nowrap()
            .when(self.disabled, |d| d.opacity(crate::tokens::DISABLED_OPACITY))
            .when(clickable, |d| d.cursor_pointer().hover(move |s| s.bg(hover_fill).border_color(hover_edge)))
            .when(ringed || self.force_focus, |d| {
                d.relative().child(crate::components::focus::inset_ring(radius::FULL, c.ring, c.background))
            })
            .when_some(self.icon, |d, icon| d.child(icon.size(IconSize::Sm).color(text.opacity(0.85))))
            // A label longer than the room the chip is given ends in an
            // ellipsis inside it rather than spilling past its edges.
            .child(div().min_w_0().truncate().child(self.text))
            .when(removable && on_remove.is_none(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(16.))
                        .child(Icon::new("x").size(IconSize::Xs).color(text.opacity(0.75))),
                )
            })
            .when_some(on_remove, |d, remove| {
                d.child(
                    div()
                        .id(remove_id)
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(16.))
                        .rounded_full()
                        .cursor_pointer()
                        .hover(move |s| s.bg(c.foreground.opacity(0.15)))
                        .child(Icon::new("x").size(IconSize::Xs).color(text.opacity(0.75)))
                        .on_click(move |event, window, cx| {
                            cx.stop_propagation();
                            remove(event, window, cx)
                        }),
                )
            })
            .when_some(on_click, |d, handler| d.on_click(move |event, window, cx| handler(event, window, cx)));
        gpui_kit::base::StyledExt::refine_style(chip, &self.style)
    }
}

crate::sizable!(Chip);
