//! A strip attached to the top edge of the surface below it, the way a chat
//! composer carries its approvals, questions and notices (T3 Code's
//! `ComposerBanner`). A header row holds an icon column, the content and the
//! actions; an optional body below lines up with the content. The banner's
//! bottom tucks under the surface drawn after it, so the two read as one
//! piece; a banner that follows another (`stacked`) squares off beneath it.
//! A list in a banner (a queue) uses `row` with rows built from the same
//! slots as the header: `banner_row`, `banner_icon`, `banner_content` and
//! `banner_actions`.
//!
//! ```ignore
//! Banner::new("question").icon(Icon::new("message-circle-question-mark"))
//!     .content(div().child("Tone"))
//!     .collapsible(open, cx.listener(|this, open: &bool, _, cx| ..))
//!     .body(options)
//! ```

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::badge::Tone;
use crate::components::button::Button;
use crate::components::icon::Icon;
use crate::styled::StyledExt as _;
use crate::tokens::{FONT, Size, Type};

/// How far a banner reaches under the surface after it.
pub const OVERLAP: Pixels = px(16.);
/// The icon column, which the body's text lines up after.
const ICON_COLUMN: f32 = 28.;

/// A row laid out like the banner's header: put `banner_icon`,
/// `banner_content` and `banner_actions` in it.
pub fn banner_row(id: impl Into<ElementId>) -> Stateful<Div> {
    div().id(id).flex().items_center().gap(px(4.)).min_h(px(ICON_COLUMN - 4.)).w_full().min_w_0().rounded(px(4.))
}

/// The row's leading column (an icon, a drag handle, or nothing).
pub fn banner_icon(child: Option<AnyElement>) -> Div {
    div().flex_none().w(px(ICON_COLUMN)).flex().items_center().justify_center().children(child)
}

/// The row's text and inline pieces.
pub fn banner_content() -> Div {
    div().flex_1().min_w_0().flex().items_center().gap(px(4.))
}

/// The row's controls, at its end.
pub fn banner_actions() -> Div {
    div().flex_none().flex().flex_wrap().justify_end().items_center().gap(px(4.))
}

type Toggle = Rc<dyn Fn(&bool, &mut Window, &mut App)>;
type Dismiss = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Banner {
    id: ElementId,
    tone: Tone,
    icon: Option<AnyElement>,
    content: Vec<AnyElement>,
    actions: Vec<AnyElement>,
    body: Option<AnyElement>,
    rows: Vec<AnyElement>,
    rows_height: Pixels,
    spacious: bool,
    stacked: bool,
    floating: bool,
    inset: Pixels,
    toggle: Option<(bool, Toggle)>,
    dismiss: Option<(SharedString, Dismiss)>,
    style: StyleRefinement,
}

impl Banner {
    pub fn new(id: impl Into<ElementId>) -> Banner {
        Banner {
            id: id.into(),
            tone: Tone::Neutral,
            icon: None,
            content: Vec::new(),
            actions: Vec::new(),
            body: None,
            rows: Vec::new(),
            rows_height: px(128.),
            spacious: false,
            stacked: false,
            floating: false,
            // The composer's corner radius: the strip's sides land on its
            // straight top edge, not inside its rounded corners.
            inset: px(16.),
            toggle: None,
            dismiss: None,
            style: StyleRefinement::default(),
        }
    }

    /// `Warning` and `Danger` tint the strip and its edge; the rest stay neutral.
    pub fn tone(mut self, tone: Tone) -> Banner {
        self.tone = tone;
        self
    }

    pub fn icon(mut self, icon: impl IntoElement) -> Banner {
        self.icon = Some(icon.into_any_element());
        self
    }

    /// The header row's text and inline pieces, laid out in a row.
    pub fn content(mut self, content: impl IntoElement) -> Banner {
        self.content.push(content.into_any_element());
        self
    }

    /// A control at the header row's end (a count, a button).
    pub fn action(mut self, action: impl IntoElement) -> Banner {
        self.actions.push(action.into_any_element());
        self
    }

    /// What shows under the header, after the icon column; it scrolls past 384 px.
    pub fn body(mut self, body: impl IntoElement) -> Banner {
        self.body = Some(body.into_any_element());
        self
    }

    /// A row of a list under the header, flush with it (see `banner_row`);
    /// the list scrolls past `rows_height`.
    pub fn row(mut self, row: impl IntoElement) -> Banner {
        self.rows.push(row.into_any_element());
        self
    }

    /// Where the rows start to scroll (128 px).
    pub fn rows_height(mut self, height: Pixels) -> Banner {
        self.rows_height = height;
        self
    }

    /// Roomier padding, for a request that waits on the user (an approval):
    /// the icon and content top-aligned, the actions centred beside them.
    pub fn spacious(mut self) -> Banner {
        self.spacious = true;
        self
    }

    /// Follows another banner: no top corners or top edge.
    pub fn stacked(mut self, stacked: bool) -> Banner {
        self.stacked = stacked;
        self
    }

    /// Stands alone instead of tucking under a surface: rounded all round.
    pub fn floating(mut self) -> Banner {
        self.floating = true;
        self
    }

    /// How far in from each side of the surface below (10 px).
    pub fn inset(mut self, inset: Pixels) -> Banner {
        self.inset = inset;
        self
    }

    /// The header row shows or hides the body; `handler` gets the next state.
    /// A chevron joins the actions.
    pub fn collapsible(mut self, open: bool, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Banner {
        self.toggle = Some((open, Rc::new(handler)));
        self
    }

    /// An × at the end of the header row.
    pub fn on_dismiss(
        mut self,
        tooltip: impl Into<SharedString>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Banner {
        self.dismiss = Some((tooltip.into(), Rc::new(handler)));
        self
    }
}

impl Styled for Banner {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// The strip's fill and edge for a tone.
pub fn banner_colors(tone: Tone, c: &crate::theme::Colors) -> (Hsla, Hsla) {
    match tone {
        Tone::Warning => (crate::mix(c.surface, c.warning, 0.12), c.warning.opacity(0.36)),
        Tone::Danger => (crate::mix(c.surface, c.danger, 0.13), c.danger.opacity(0.48)),
        // A step off the surface below, so the strip reads in themes whose
        // surface and background are one colour.
        _ => (crate::mix(c.surface, c.foreground, 0.03), c.foreground.opacity(0.1)),
    }
}

impl RenderOnce for Banner {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let (fill, edge) = banner_colors(self.tone, &c);
        let open = self.toggle.as_ref().is_none_or(|(open, _)| *open);
        // Spacious banners keep the compact ones' icon column (4 px in, 28
        // wide), so icons and text line up down a stack; only the vertical
        // padding and the room after the actions grow.
        let (pad_x, pad_y) = (px(4.), if self.spacious { px(10.) } else { px(4.) });
        let pad_right = if self.spacious { px(10.) } else { pad_x };
        let icon_color = if self.tone == Tone::Warning { c.warning } else { c.muted_foreground };
        let mut actions = self.actions;
        if let Some((open, _)) = &self.toggle {
            let chevron = if *open { "chevron-down" } else { "chevron-up" };
            actions.push(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(Size::Xs.height())
                    .child(Icon::new(chevron).size_px(px(14.)).color(c.muted_foreground))
                    .into_any_element(),
            );
        }
        if let Some((tooltip, handler)) = self.dismiss.clone() {
            let id = ElementId::Name(format!("{}-dismiss", self.id).into());
            actions.push(
                Button::new(id)
                    .icon("x")
                    .ghost()
                    .xsmall()
                    .tooltip(tooltip)
                    .on_click(move |event, window, cx| handler(event, window, cx))
                    .into_any_element(),
            );
        }
        let header_id = ElementId::Name(format!("{}-header", self.id).into());
        let no_icon = self.icon.is_none();
        let mut header = banner_row(header_id)
            .rounded(px(6.))
            .when(self.spacious, |d| d.items_start())
            .child(banner_icon(self.icon).when(self.spacious, |d| d.h(px(18.)).items_center()).text_color(icon_color))
            .child(banner_content().when(no_icon, |d| d.pl(px(6.))).children(self.content))
            .when(!actions.is_empty(), |d| {
                d.child(banner_actions().self_center().when(self.spacious, |d| d.gap(px(6.))).children(actions))
            });
        if let Some((open, handler)) = self.toggle {
            header = header.cursor_pointer().on_click(move |_, window, cx| handler(&!open, window, cx));
        }
        let body_id = ElementId::Name(format!("{}-body", self.id).into());
        let rows_id = ElementId::Name(format!("{}-rows", self.id).into());
        let radius = px(16.);
        let banner = div()
            .id(self.id)
            .flex()
            .flex_col()
            .min_w_0()
            .mx(self.inset)
            .pl(pad_x)
            .pr(pad_right)
            .pt(pad_y)
            .when(!self.floating, |d| d.mb(-OVERLAP).pb(pad_y + OVERLAP).rounded_t(if self.stacked { px(0.) } else { radius }))
            .when(self.floating, |d| d.pb(pad_y).rounded(radius))
            // A stacked banner keeps a top edge: the seam where it squares
            // off beneath the one before.
            .border_1()
            .border_color(edge)
            .bg(fill)
            .shadow_sm()
            .font_family(FONT)
            .text_style(Type::Small)
            .text_color(c.foreground)
            .child(header)
            .when(open && !self.rows.is_empty(), |d| {
                d.child(div().id(rows_id).flex().flex_col().gap(px(1.)).max_h(self.rows_height).overflow_y_scroll().children(self.rows))
            })
            .when_some(self.body.filter(|_| open), |d, body| {
                d.child(div().id(body_id).max_h(px(384.)).overflow_y_scroll().pl(px(ICON_COLUMN + 4.)).pr(px(4.)).pb(px(4.)).child(body))
            });
        gpui_kit::base::StyledExt::refine_style(banner, &self.style)
    }
}
