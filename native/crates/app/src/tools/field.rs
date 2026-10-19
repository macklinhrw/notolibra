//! A text field as a view of its own. Inside a list's view, an `Input`'s
//! caret and edits would redraw the whole list each time (the explorer's
//! filter measured 3,327 redraws in one latency run; README, Files
//! explorer), so each tool's field is its own view and the tool hears its
//! changes and keys through callbacks.

use gpui_kit::component::input::{Enter, Escape, Input, InputEvent, InputState, MoveDown, MovePageDown, MovePageUp, MoveUp};
use gpui_kit::*;
use std::rc::Rc;

/// Keys a tool handles while its field has focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKey {
    Up,
    Down,
    PageUp,
    PageDown,
    /// Enter, with ⌘ (`secondary`) and ⇧.
    Enter { secondary: bool, shift: bool },
    Escape,
}

type KeyHandler = Rc<dyn Fn(FieldKey, &mut Window, &mut App) -> bool>;

pub struct Field {
    pub state: Entity<InputState>,
    /// Text size and colour.
    size: f32,
    color: Hsla,
    on_key: Option<KeyHandler>,
    _changes: Subscription,
}

impl Field {
    /// A field whose text changes call `on_change`.
    pub fn new(placeholder: &str, value: &str, size: f32, window: &mut Window, cx: &mut Context<Self>, on_change: impl Fn(String, &mut Window, &mut App) + 'static) -> Field {
        let state = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder.to_owned()).default_value(value.to_owned()));
        let changes = cx.subscribe_in(&state, window, move |_, state, event: &InputEvent, window, cx| {
            if let InputEvent::Change = event {
                let text = state.read(cx).value().to_string();
                on_change(text, window, cx);
            }
        });
        Field { state, size, color: gpui_kit::transparent_black(), on_key: None, _changes: changes }
    }

    pub fn on_key(&mut self, handler: impl Fn(FieldKey, &mut Window, &mut App) -> bool + 'static) {
        self.on_key = Some(Rc::new(handler));
    }

    pub fn text(&self, cx: &App) -> String {
        self.state.read(cx).value().to_string()
    }

    pub fn set_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.text(cx) != text {
            self.state.update(cx, |state, cx| state.set_value(text.to_owned(), window, cx));
        }
    }

    pub fn is_focused(&self, window: &Window, cx: &App) -> bool {
        self.state.read(cx).focus_handle(cx).is_focused(window)
    }

    pub fn set_color(&mut self, color: Hsla) {
        self.color = color;
    }
}

/// Focuses a field's input.
pub fn focus(field: &Entity<Field>, window: &mut Window, cx: &mut App) {
    let state = field.read(cx).state.clone();
    state.update(cx, |state, cx| state.focus(window, cx));
}

fn key_listener<A: Action>(handler: Option<KeyHandler>, key: impl Fn(&A) -> FieldKey + 'static) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    move |action, window, cx| {
        if let Some(handler) = &handler
            && handler(key(action), window, cx)
        {
            cx.stop_propagation();
        }
    }
}

impl Render for Field {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let handler = self.on_key.clone();
        div()
            .flex_1()
            .min_w_0()
            .h(px(self.size * 1.5))
            .flex()
            .items_center()
            .overflow_hidden()
            .capture_action(key_listener::<MoveUp>(handler.clone(), |_| FieldKey::Up))
            .capture_action(key_listener::<MoveDown>(handler.clone(), |_| FieldKey::Down))
            .capture_action(key_listener::<MovePageUp>(handler.clone(), |_| FieldKey::PageUp))
            .capture_action(key_listener::<MovePageDown>(handler.clone(), |_| FieldKey::PageDown))
            .capture_action(key_listener::<Enter>(handler.clone(), |a: &Enter| FieldKey::Enter { secondary: a.secondary, shift: a.shift }))
            .capture_action(key_listener::<Escape>(handler, |_| FieldKey::Escape))
            // `input { font: inherit }` takes `:root`'s line height, 1.5.
            .child(Input::new(&self.state).appearance(false).px_0().py_0().h(px(self.size * 1.5)).text_size(px(self.size)).text_color(self.color))
    }
}
