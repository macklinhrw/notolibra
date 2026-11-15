//! A composer's toolbar control (T3 Code's `ComposerControl`, upstream
//! 67eebaca2): the model, effort, permission and attach triggers beside a
//! chat's Send button. A ghost [`Button`] at the composer's own metrics, so
//! it has the button's hover, pressed, focus-ring and disabled states.
//!
//! - `Size::Md` (the default): 28 px, 14 px medium at 80 % ink, 16 px icons.
//! - `Size::Sm`: 24 px, 12 px normal at 70 % ink, 14 px icons (narrow panes).
//!
//! Icons rest in the muted colour and take the label's colour on hover.
//! A press doesn't take focus from the composer (`tab_stop(false)` unless
//! asked), so typing carries on after a click.
//!
//! ```ignore
//! ComposerControl::new("chat-model").leading(logo).label("GPT-5").chevron().on_click(..)
//! ComposerControl::new("attach").icon("paperclip").tooltip("Attach files")
//! ```

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::button::{Button, GROUP};
use crate::components::icon::Icon;
use crate::components::tooltip::Tip;
use crate::tokens::{Size, radius};

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct ComposerControl {
    id: ElementId,
    size: Size,
    leading: Vec<AnyElement>,
    icon: Option<SharedString>,
    label: Option<SharedString>,
    label_max: Option<Pixels>,
    chevron: bool,
    open: bool,
    disabled: bool,
    tab_stop: bool,
    tooltip: Option<Tip>,
    on_click: Option<ClickHandler>,
    children: Vec<AnyElement>,
}

impl ComposerControl {
    pub fn new(id: impl Into<ElementId>) -> ComposerControl {
        ComposerControl {
            id: id.into(),
            size: Size::Md,
            leading: Vec::new(),
            icon: None,
            label: None,
            label_max: None,
            chevron: false,
            open: false,
            disabled: false,
            tab_stop: false,
            tooltip: None,
            on_click: None,
            children: Vec::new(),
        }
    }

    /// The Lucide icon `name` before the label (alone, the control is square).
    pub fn icon(mut self, name: &str) -> ComposerControl {
        self.icon = Some(SharedString::from(name.to_owned()));
        self
    }

    /// Any element before the label (a provider's mark, effort bars); each
    /// call adds one.
    pub fn leading(mut self, element: impl IntoElement) -> ComposerControl {
        self.leading.push(element.into_any_element());
        self
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> ComposerControl {
        self.label = Some(label.into());
        self
    }

    /// The widest the label is drawn; longer ones end with an ellipsis.
    pub fn label_max(mut self, width: Pixels) -> ComposerControl {
        self.label_max = Some(width);
        self
    }

    /// A chevron after the label: the control opens a menu.
    pub fn chevron(mut self) -> ComposerControl {
        self.chevron = true;
        self
    }

    /// Its menu is open: drawn pressed, no tooltip.
    pub fn open(mut self, open: bool) -> ComposerControl {
        self.open = open;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> ComposerControl {
        self.disabled = disabled;
        self
    }

    /// Whether Tab stops on it and a press focuses it (default false: the
    /// composer keeps focus).
    pub fn tab_stop(mut self, tab_stop: bool) -> ComposerControl {
        self.tab_stop = tab_stop;
        self
    }

    pub fn tooltip(mut self, text: impl Into<SharedString>) -> ComposerControl {
        self.tooltip = Some(Tip::new(text));
        self
    }

    pub fn tooltip_with(mut self, tip: Tip) -> ComposerControl {
        self.tooltip = Some(tip);
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> ComposerControl {
        self.on_click = Some(Box::new(handler));
        self
    }

    fn icon_only(&self) -> bool {
        self.label.is_none() && self.children.is_empty() && !self.chevron
    }

    /// The control's metrics at `size`: height, horizontal padding, gap,
    /// text size, line height, icon size.
    pub fn metrics(size: Size) -> (Pixels, Pixels, Pixels, Pixels, Pixels, Pixels) {
        match size {
            Size::Xs | Size::Sm => (px(24.), px(7.), px(4.), px(12.), px(16.), px(14.)),
            _ => (px(28.), px(8.), px(6.), px(14.), px(20.), px(16.)),
        }
    }
}

impl ParentElement for ComposerControl {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ComposerControl {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = *crate::colors(cx);
        let small = matches!(self.size, Size::Xs | Size::Sm);
        let (height, pad, gap, text, line, icon_px) = ComposerControl::metrics(self.size);
        let icon_only = self.icon_only();
        let ink = c.foreground.opacity(if small { 0.7 } else { 0.8 });
        let icon = |name: &str| Icon::new(name).size_px(icon_px).color(c.muted_foreground).group_hover(GROUP, c.hover_foreground);
        let mut button = Button::new(self.id)
            .ghost()
            .with_size(if small { Size::Sm } else { Size::Md })
            .tab_stop(self.tab_stop)
            .open(self.open)
            .disabled(self.disabled)
            .h(height)
            .rounded(radius::LG)
            .gap(gap)
            .text_size(text)
            .line_height(line)
            .font_weight(if small { FontWeight::NORMAL } else { crate::tokens::CONTROL_WEIGHT })
            .when(!self.open, |b| b.text_color(ink))
            .when(icon_only, |b| b.w(height).px_0().justify_center())
            .when(!icon_only, |b| b.px(pad))
            .children(self.leading)
            .when_some(self.icon, |b, name| b.child(icon(&name)))
            .when_some(self.label, |b, label| {
                b.child(div().min_w_0().truncate().when_some(self.label_max, |d, max| d.max_w(max)).child(label))
            })
            .children(self.children)
            .when(self.chevron, |b| {
                b.child(
                    Icon::new("chevron-down")
                        .size_px(if small { px(12.) } else { px(14.) })
                        .color(c.muted_foreground)
                        .group_hover(GROUP, c.hover_foreground),
                )
            });
        if let Some(tip) = self.tooltip {
            button = button.tooltip_with(tip);
        }
        if let Some(handler) = self.on_click {
            button = button.on_click(handler);
        }
        button
    }
}

crate::sizable!(ComposerControl);

#[cfg(test)]
mod tests {
    use super::ComposerControl;
    use crate::tokens::Size;
    use gpui_kit::px;

    /// T3's `sm` and `xs` composer controls: 28 / 14 / 16 and 24 / 12 / 14,
    /// on the 4 px grid, the text's line inside the control.
    #[test]
    fn composer_control_metrics_match_t3() {
        let (h, _, _, text, line, icon) = ComposerControl::metrics(Size::Md);
        assert_eq!((h, text, icon), (px(28.), px(14.), px(16.)));
        assert!(line < h);
        let (h, _, _, text, line, icon) = ComposerControl::metrics(Size::Sm);
        assert_eq!((h, text, icon), (px(24.), px(12.), px(14.)));
        assert!(line < h);
    }
}
