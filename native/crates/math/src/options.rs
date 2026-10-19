//! `Options.ts`: the style, size, colour and font a group is built with.

use crate::font_metrics::{FontMetrics, get_global_metrics};
use crate::style::Style;
use std::rc::Rc;

/// `sizeStyleMap`: for each size, its [text, script, scriptscript] sizes.
const SIZE_STYLE_MAP: [[usize; 3]; 11] = [
    [1, 1, 1], [2, 1, 1], [3, 1, 1], [4, 2, 1], [5, 2, 1], [6, 3, 1],
    [7, 4, 2], [8, 6, 3], [9, 7, 6], [10, 8, 7], [11, 10, 9],
];

/// `sizeMultipliers`.
pub const SIZE_MULTIPLIERS: [f64; 11] = [0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.2, 1.44, 1.728, 2.074, 2.488];

fn size_at_style(size: usize, style: Style) -> usize {
    if style.size() < 2 { size } else { SIZE_STYLE_MAP[size - 1][style.size() as usize - 1] }
}

/// `sizingClasses` names: `["katex-sizing", "reset-sizeN", "sizeM"]`.
pub const RESET_SIZE: [&str; 11] = [
    "reset-size1", "reset-size2", "reset-size3", "reset-size4", "reset-size5", "reset-size6",
    "reset-size7", "reset-size8", "reset-size9", "reset-size10", "reset-size11",
];
pub const SIZE: [&str; 11] = ["size1", "size2", "size3", "size4", "size5", "size6", "size7", "size8", "size9", "size10", "size11"];

#[derive(Clone, Debug)]
pub struct Options {
    pub style: Style,
    pub color: Option<Rc<str>>,
    pub size: usize,
    pub text_size: usize,
    pub phantom: bool,
    /// `MathFont`, "" for none.
    pub font: &'static str,
    /// `TextFont`.
    pub font_family: &'static str,
    /// `FontWeight`.
    pub font_weight: &'static str,
    /// `FontShape`.
    pub font_shape: &'static str,
    pub size_multiplier: f64,
    pub max_size: f64,
    pub min_rule_thickness: f64,
}

impl Options {
    pub const BASESIZE: usize = 6;

    pub fn new(style: Style, max_size: f64, min_rule_thickness: f64) -> Self {
        Options {
            style,
            color: None,
            size: Self::BASESIZE,
            text_size: Self::BASESIZE,
            phantom: false,
            font: "",
            font_family: "",
            font_weight: "",
            font_shape: "",
            size_multiplier: SIZE_MULTIPLIERS[Self::BASESIZE - 1],
            max_size,
            min_rule_thickness,
        }
    }

    /// `extend`: a copy whose size multiplier follows its size.
    fn extend(&self, f: impl FnOnce(&mut Options)) -> Options {
        let mut next = self.clone();
        f(&mut next);
        next.size_multiplier = SIZE_MULTIPLIERS[next.size - 1];
        next
    }

    pub fn having_style(&self, style: Style) -> Options {
        if self.style == style {
            self.clone()
        } else {
            self.extend(|o| {
                o.style = style;
                o.size = size_at_style(o.text_size, style);
            })
        }
    }

    pub fn having_cramped_style(&self) -> Options {
        self.having_style(self.style.cramp())
    }

    pub fn having_size(&self, size: usize) -> Options {
        if self.size == size && self.text_size == size {
            self.clone()
        } else {
            self.extend(|o| {
                o.style = o.style.text();
                o.size = size;
                o.text_size = size;
            })
        }
    }

    /// `havingBaseStyle`; `None` changes to at least `\textstyle`.
    pub fn having_base_style(&self, style: Option<Style>) -> Options {
        let style = style.unwrap_or_else(|| self.style.text());
        let want_size = size_at_style(Self::BASESIZE, style);
        if self.size == want_size && self.text_size == Self::BASESIZE && self.style == style {
            self.clone()
        } else {
            self.extend(|o| {
                o.style = style;
                o.size = want_size;
            })
        }
    }

    pub fn having_base_sizing(&self) -> Options {
        let size = match self.style.id() {
            4 | 5 => 3,
            6 | 7 => 1,
            _ => 6,
        };
        self.extend(|o| {
            o.style = o.style.text();
            o.size = size;
        })
    }

    pub fn with_color(&self, color: Rc<str>) -> Options {
        self.extend(|o| o.color = Some(color))
    }

    pub fn with_phantom(&self) -> Options {
        self.extend(|o| o.phantom = true)
    }

    pub fn with_font(&self, font: &'static str) -> Options {
        self.extend(|o| o.font = font)
    }

    pub fn with_text_font_family(&self, family: &'static str) -> Options {
        self.extend(|o| {
            o.font_family = family;
            o.font = "";
        })
    }

    pub fn with_text_font_weight(&self, weight: &'static str) -> Options {
        self.extend(|o| {
            o.font_weight = weight;
            o.font = "";
        })
    }

    pub fn with_text_font_shape(&self, shape: &'static str) -> Options {
        self.extend(|o| {
            o.font_shape = shape;
            o.font = "";
        })
    }

    /// `sizingClasses`.
    pub fn sizing_classes(&self, old: &Options) -> Vec<&'static str> {
        if old.size != self.size { vec!["katex-sizing", RESET_SIZE[old.size - 1], SIZE[self.size - 1]] } else { vec![] }
    }

    /// `baseSizingClasses`.
    pub fn base_sizing_classes(&self) -> Vec<&'static str> {
        if self.size != Self::BASESIZE {
            vec!["katex-sizing", RESET_SIZE[self.size - 1], SIZE[Self::BASESIZE - 1]]
        } else {
            vec![]
        }
    }

    pub fn font_metrics(&self) -> &'static FontMetrics {
        get_global_metrics(self.size)
    }

    /// `getColor`.
    pub fn get_color(&self) -> Option<Rc<str>> {
        if self.phantom { Some("transparent".into()) } else { self.color.clone() }
    }
}
