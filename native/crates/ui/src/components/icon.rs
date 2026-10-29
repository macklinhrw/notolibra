//! Lucide icons, by name (the app's asset source thins their stroke to 1.7).

use gpui_kit::*;

use crate::tokens::IconSize;

/// The Lucide icon `name` (`icons/<name>.svg`), at a token size, in the
/// muted foreground unless coloured.
#[derive(IntoElement, Clone)]
pub struct Icon {
    path: SharedString,
    size: Pixels,
    color: Option<Hsla>,
    group_hover: Option<(SharedString, Hsla)>,
    style: StyleRefinement,
}

impl Icon {
    pub fn new(name: &str) -> Icon {
        Icon::from_path(format!("icons/{name}.svg"))
    }

    /// The icon `name` filled with its colour (`filled-icons/<name>.svg`,
    /// which the app's asset source derives): a set bookmark, a star.
    pub fn filled(name: &str) -> Icon {
        Icon::from_path(format!("filled-icons/{name}.svg"))
    }

    /// An icon from any asset path (filled variants, provider marks).
    pub fn from_path(path: impl Into<SharedString>) -> Icon {
        Icon { path: path.into(), size: IconSize::Md.px(), color: None, group_hover: None, style: StyleRefinement::default() }
    }

    pub fn size(mut self, size: IconSize) -> Icon {
        self.size = size.px();
        self
    }

    /// An off-scale size, for icons that illustrate rather than label
    /// (empty states).
    pub fn size_px(mut self, size: Pixels) -> Icon {
        self.size = size;
        self
    }

    pub fn color(mut self, color: Hsla) -> Icon {
        self.color = Some(color);
        self
    }

    /// `color` while the pointer is over the gpui group `group` (an icon
    /// can't inherit its parent's hover text colour).
    pub fn group_hover(mut self, group: impl Into<SharedString>, color: Hsla) -> Icon {
        self.group_hover = Some((group.into(), color));
        self
    }

    pub fn path(&self) -> &SharedString {
        &self.path
    }
}

impl Styled for Icon {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Icon {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let color = self.color.unwrap_or(crate::colors(cx).muted_foreground);
        let icon = svg().path(self.path).size(self.size).flex_none().text_color(color);
        let icon = match self.group_hover {
            Some((group, hover)) => icon.group_hover(group, move |style| style.text_color(hover)),
            None => icon,
        };
        gpui_kit::base::StyledExt::refine_style(icon, &self.style)
    }
}
