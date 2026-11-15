//! The "Collapse till" dialog (src/components/CollapseTillDialog.tsx): how
//! many fold levels stay visible in the note or the focused branch.

use gpui::{App, Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div, prelude::*, px};
use gpui_kit::gpui;
use ui::StyledExt as _;

/// The dialog's body: the chosen level as text, the slider, its endpoints
/// and the help line.
pub struct CollapseTill {
    levels: usize,
    max: usize,
    scope: &'static str,
}

impl CollapseTill {
    pub fn levels(&self, _: &App) -> usize {
        self.levels.clamp(1, self.max)
    }
}

impl Render for CollapseTill {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let levels = self.levels(cx);
        let max = self.max;
        let selected =
            if levels == max { format!("All {max} levels") } else { format!("{levels} {}", if levels == 1 { "level" } else { "levels" }) };
        let c = ::ui::colors(cx);
        let muted = c.muted_foreground;
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(div().text_color(muted).child(format!("Choose how many levels stay visible in {}.", self.scope)))
            .child(div().flex().justify_between().child("Levels to show").child(div().text_color(c.accent).tabular_nums().child(selected)))
            .child(::ui::Slider::new("collapse-till-levels", levels as f32).range(1., max as f32).step(1.).w_full().on_change(cx.listener(
                |this, value: &f32, _, cx| {
                    this.levels = value.round() as usize;
                    cx.notify();
                },
            )))
            .child(div().flex().justify_between().text_style(::ui::Type::Caption).text_color(muted).child("Top level").child("All levels"))
            .child(
                div().text_style(::ui::Type::Small).text_color(muted).child(format!(
                    "1 shows only the top level. Each extra level reveals its children. Choose {max} to expand everything."
                )),
            )
    }
}

/// Opens the dialog; `apply` gets the chosen number of levels.
pub fn open(
    max: usize,
    initial: usize,
    scope: &'static str,
    apply: impl Fn(usize, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let max = max.max(1);
    let body: Entity<CollapseTill> = cx.new(|_| CollapseTill { levels: initial.clamp(1, max), max, scope });
    let apply = std::rc::Rc::new(apply);
    ::ui::open_dialog(window, cx, move |_, _| {
        let (body, apply, enter, enter_body) = (body.clone(), apply.clone(), apply.clone(), body.clone());
        ::ui::Dialog::new("collapse-till")
            .title("Collapse till")
            .width(px(420.))
            .child(body.clone())
            .action(
                ::ui::Button::new("collapse-till-cancel")
                    .label("Cancel")
                    .outline()
                    .on_click(|_, window, cx| ::ui::close_dialog(window, cx)),
            )
            .action(::ui::Button::new("collapse-till-apply").label("Apply").primary().on_click(move |_, window, cx| {
                let levels = body.read(cx).levels(cx);
                apply(levels, window, cx);
                ::ui::close_dialog(window, cx);
            }))
            .on_confirm(move |_, window, cx| {
                let levels = enter_body.read(cx).levels(cx);
                enter(levels, window, cx);
                ::ui::close_dialog(window, cx);
            })
    });
}
