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
            Tone::Neutral => (c.foreground.opacity(0.08), c.muted_foreground),
            Tone::Accent => (c.accent_soft, c.accent),
            Tone::Success => (c.success_soft(), c.success),
            Tone::Warning => (c.warning_soft(), c.warning),
            Tone::Danger => (c.danger_soft(), c.danger),
        }
    }

    /// (fill, text) for a solid badge.
    pub fn solid(self, c: &Colors) -> (Hsla, Hsla) {
        match self {
            Tone::Neutral => (c.muted_foreground, c.background),
            Tone::Accent => (c.accent, c.accent_foreground),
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
        Badge { text: text.into(), tone: Tone::Danger, solid: true, outline: false, dot: false, count: true, style: StyleRefinement::default() }
    }

    pub fn new(text: impl Into<SharedString>) -> Badge {
        Badge { text: text.into(), tone: Tone::Neutral, solid: false, outline: false, dot: false, count: false, style: StyleRefinement::default() }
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
            .when(self.count, |d| d.h(px(16.)).min_w(px(16.)).px(px(4.)).rounded(radius::FULL).text_size(px(10.)).line_height(px(16.)).font_weight(FontWeight::BOLD))
            .font_family(FONT)
            .whitespace_nowrap()
            .text_color(text)
            .when(!self.outline, |d| d.bg(fill))
            .when(self.outline, |d| d.border_1().border_color(text.opacity(0.5)))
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
    colors: Option<(Hsla, Hsla)>,
    size: Size,
    style: StyleRefinement,
}

impl Chip {
    pub fn new(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Chip {
        Chip { id: id.into(), text: text.into(), icon: None, tone: Tone::Neutral, selected: false, on_click: None, on_remove: None, force_hover: false, colors: None, size: Size::Sm, style: StyleRefinement::default() }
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
}

impl Styled for Chip {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Chip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let (fill, text) = if self.selected { (c.accent_soft, c.accent) } else { self.tone.soft(&c) };
        let text = if self.tone == Tone::Neutral && !self.selected { c.foreground } else { text };
        let (fill, text) = self.colors.filter(|_| !self.selected).unwrap_or((fill, text));
        let (height, type_) = match self.size {
            Size::Xs => (px(18.), Type::Caption),
            Size::Sm => (px(22.), Type::Small),
            Size::Md => (px(24.), Type::Body),
            Size::Lg => (px(26.), Type::Large),
            Size::Xl => (px(28.), Type::Title),
        };
        let hover_fill = if self.selected { c.accent_soft } else { c.foreground.opacity(0.13) };
        let clickable = self.on_click.is_some();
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
            .pr(px(if self.on_remove.is_some() { 3. } else { 8. }))
            .rounded(radius::FULL)
            .bg(if self.force_hover { hover_fill } else { fill })
            .border_1()
            .border_color(if self.selected { c.accent.opacity(0.5) } else { gpui_kit::transparent_black() })
            .font_family(FONT)
            .text_style(type_)
            .text_color(text)
            .whitespace_nowrap()
            .when(clickable, |d| d.cursor_pointer().hover(move |s| s.bg(hover_fill)))
            .when(ringed, |d| d.relative().child(crate::components::focus::ring(radius::FULL, c.ring)))
            .when_some(self.icon, |d, icon| d.child(icon.size(IconSize::Xs).color(text)))
            // A label longer than the room the chip is given ends in an
            // ellipsis inside it rather than spilling past its edges.
            .child(div().min_w_0().truncate().child(self.text))
            .when_some(self.on_remove, |d, remove| {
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
                        .child(Icon::new("x").size(IconSize::Xs).color(text))
                        .on_click(move |event, window, cx| {
                            cx.stop_propagation();
                            remove(event, window, cx)
                        }),
                )
            })
            .when_some(self.on_click, |d, handler| d.on_click(move |event, window, cx| handler(event, window, cx)));
        gpui_kit::base::StyledExt::refine_style(chip, &self.style)
    }
}

crate::sizable!(Chip);
