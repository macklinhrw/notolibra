//! The "Collapse till" dialog (src/components/CollapseTillDialog.tsx): how
//! many fold levels stay visible in the note or the focused branch.

use gpui_kit::gpui;
use note_model::palette::Var;
use gpui::{App, Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div, prelude::*, px};
use gpui_kit::component::{
    WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::{DialogAction, DialogClose, DialogFooter},
    slider::{Slider, SliderState},
};

/// The dialog's body: the chosen level as text, the slider, its endpoints
/// and the help line.
pub struct CollapseTill {
    slider: Entity<SliderState>,
    max: usize,
    scope: &'static str,
}

impl CollapseTill {
    pub fn levels(&self, cx: &App) -> usize {
        (self.slider.read(cx).value().end().round() as usize).clamp(1, self.max)
    }
}

impl Render for CollapseTill {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let levels = self.levels(cx);
        let max = self.max;
        let selected = if levels == max {
            format!("All {max} levels")
        } else {
            format!("{levels} {}", if levels == 1 { "level" } else { "levels" })
        };
        let c = crate::appearance::colors(cx);
        let muted = c[Var::NoteMuted];
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .text_size(px(13.))
            .child(div().text_color(muted).child(format!("Choose how many levels stay visible in {}.", self.scope)))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child("Levels to show")
                    .child(div().text_color(c[Var::NoteLink]).child(selected)),
            )
            .child(Slider::new(&self.slider))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(px(11.))
                    .text_color(muted)
                    .child("Top level")
                    .child("All levels"),
            )
            .child(div().text_size(px(12.)).text_color(muted).child(format!(
                "1 shows only the top level. Each extra level reveals its children. Choose {max} to expand everything."
            )))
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
    let slider = cx.new(|_| {
        SliderState::new()
            .min(1.)
            .max(max as f32)
            .step(1.)
            .default_value(initial.clamp(1, max) as f32)
    });
    let body = cx.new(|cx: &mut Context<CollapseTill>| {
        cx.observe(&slider, |_, _, cx| cx.notify()).detach();
        CollapseTill { slider, max, scope }
    });
    let apply = std::rc::Rc::new(apply);
    window.open_dialog(cx, move |dialog, _, _| {
        let (body, apply) = (body.clone(), apply.clone());
        dialog
            .title("Collapse till")
            .width(px(420.))
            .child(body.clone())
            .footer(
                DialogFooter::new()
                    .child(DialogClose::new().trigger(|button| button.label("Cancel")))
                    .child(DialogAction::new().child(Button::new("collapse-till-apply").primary().label("Apply"))),
            )
            .on_ok(move |_, window, cx: &mut App| {
                let levels = body.read(cx).levels(cx);
                apply(levels, window, cx);
                true
            })
    });
}
