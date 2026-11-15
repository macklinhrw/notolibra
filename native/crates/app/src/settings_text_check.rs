//! Settings → Text generation, driven as a person would for the hidden
//! checks (the titles check, `NOTOLIBRA_CHAT_TEST=titles`, and the
//! suggestions check, `NOTOLIBRA_SUGGEST_TEST=1`): clicks on the dialog's
//! triggers, the model dropup's search typed with real keys and Return,
//! clicks on the effort menu's choices and on the reset.

use super::{Category, SettingsDialog, TextPart};
use crate::text_models::TextFeature;
use crate::checks::code::check::Driver;
use gpui_kit::*;

const RETURN: u16 = 36;

async fn click(d: &Driver, at: Point<Pixels>, cx: &mut AsyncApp) {
    let modifiers = Modifiers::default();
    for event in [
        PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }),
        PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, modifiers, click_count: 1, first_mouse: false }),
        PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers, click_count: 1 }),
    ] {
        d.with_window(cx, |window, cx| window.dispatch_event(event, cx));
        d.draw();
    }
    d.frames(150, cx).await;
}

pub fn dialog(d: &Driver, cx: &mut AsyncApp) -> Option<Entity<SettingsDialog>> {
    d.with_window(cx, |window, cx| super::dialog_in(window, cx)).flatten()
}

/// Opens Settings at Text generation; whether it shows.
pub async fn open(d: &Driver, cx: &mut AsyncApp) -> bool {
    cx.update(|cx| super::open_at(Category::TextGeneration, cx));
    d.frames(800, cx).await;
    dialog(d, cx).is_some_and(|dialog| cx.update(|cx| dialog.read(cx).category()) == Category::TextGeneration)
}

pub async fn close(d: &Driver, cx: &mut AsyncApp) {
    d.with_window(cx, super::close_for_test);
    d.frames(150, cx).await;
}

/// The open popup.
pub fn popup(d: &Driver, cx: &mut AsyncApp) -> Option<(TextFeature, TextPart)> {
    let dialog = dialog(d, cx)?;
    cx.update(|cx| dialog.read(cx).text_popup_for_test()).and_then(|(row, part)| match row {
        super::ModelRow::Text(feature) => Some((feature, part)),
        _ => None,
    })
}

/// Clicks `part`'s trigger for `feature`; whether it was drawn.
pub async fn click_part(d: &Driver, feature: TextFeature, part: TextPart, cx: &mut AsyncApp) -> bool {
    let Some(dialog) = dialog(d, cx) else { return false };
    let Some(bounds) = cx.update(|cx| dialog.read(cx).text_bounds_for_test(feature, part)) else { return false };
    click(d, bounds.center(), cx).await;
    true
}

/// Whether `part`'s trigger is drawn for `feature` now.
pub fn shown(d: &Driver, feature: TextFeature, part: TextPart, cx: &mut AsyncApp) -> bool {
    // A trigger no longer drawn keeps its last bounds: read them fresh.
    let Some(dialog) = dialog(d, cx) else { return false };
    d.draw();
    cx.update(|cx| dialog.read(cx).text_bounds_for_test(feature, part)).is_some()
}

/// Opens the model dropup with a click, types `query` into its search and
/// chooses the first match with Return. Whether it opened and then closed.
pub async fn choose_model(d: &Driver, feature: TextFeature, query: &str, cx: &mut AsyncApp) -> bool {
    if !click_part(d, feature, TextPart::Model, cx).await {
        return false;
    }
    let opened = popup(d, cx) == Some((feature, TextPart::Model));
    d.type_text(query);
    d.frames(150, cx).await;
    d.key(RETURN, "\r", 0);
    d.frames(250, cx).await;
    opened && popup(d, cx).is_none()
}

/// Opens the effort menu with a click and clicks `effort`. Whether both landed.
pub async fn choose_effort(d: &Driver, feature: TextFeature, effort: &str, cx: &mut AsyncApp) -> bool {
    if !click_part(d, feature, TextPart::Traits, cx).await {
        return false;
    }
    let opened = popup(d, cx) == Some((feature, TextPart::Traits));
    d.frames(100, cx).await;
    let Some(dialog) = dialog(d, cx) else { return false };
    let Some(row) = cx.update(|cx| dialog.read(cx).trait_bounds_for_test(effort)) else { return false };
    click(d, row.center(), cx).await;
    opened && popup(d, cx).is_none()
}

/// Clicks the trigger twice: the second click closes what the first opened.
pub async fn toggles(d: &Driver, feature: TextFeature, part: TextPart, cx: &mut AsyncApp) -> bool {
    click_part(d, feature, part, cx).await;
    let opened = popup(d, cx) == Some((feature, part));
    click_part(d, feature, part, cx).await;
    opened && popup(d, cx).is_none()
}

/// The dialog's area, for a picture.
pub fn bounds(d: &Driver, cx: &mut AsyncApp) -> Option<Bounds<Pixels>> {
    d.with_window(cx, |window, _| {
        let viewport = window.viewport_size();
        let (w, h) = (px(980.).min(viewport.width - px(48.)), px(710.).min(viewport.height - px(64.)));
        Bounds::new(point((viewport.width - w) / 2., (viewport.height - h) / 2.), size(w, h))
    })
}
