//! A text input as a view of its own, for fields inside large views.
//!
//! An `Input`'s caret blink and each keystroke redraw the view that draws it.
//! Drawn inside a list's view, that redraws the whole list each time (the
//! explorer's filter measured 3,327 redraws in one latency run;
//! native/README.md, Files explorer). A `TextInput` is its own view, so only it
//! redraws; its owner hears changes and keys through callbacks.
//! [`TextField::input`](crate::TextField::input) draws the field's frame
//! around one.
//!
//! ```ignore
//! let filter = cx.new(|cx| TextInput::new("Filter files…", "", window, cx, |text, _, cx| ..));
//! filter.update(cx, |input, _| input.on_key(|key, _, cx| key == InputKey::Escape));
//! TextField::input(&filter).leading_icon("search")
//! ```

use std::rc::Rc;

use gpui_kit::component::input::{
    Enter, Escape, Input, InputEvent, InputState, MoveDown, MoveLeft, MovePageDown, MovePageUp, MoveRight, MoveUp,
};
use gpui_kit::*;

/// Keys an input's owner can take while it has focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputKey {
    Up,
    Down,
    /// ← and →: the caret's keys, which an owner can take (return true).
    Left,
    Right,
    PageUp,
    PageDown,
    /// Enter, with ⌘ (`secondary`) and ⇧.
    Enter {
        secondary: bool,
        shift: bool,
    },
    Escape,
}

type KeyHandler = Rc<dyn Fn(InputKey, &mut Window, &mut App) -> bool>;

pub struct TextInput {
    pub state: Entity<InputState>,
    text_size: Option<Pixels>,
    color: Option<Hsla>,
    on_key: Option<KeyHandler>,
    _changes: Subscription,
}

impl TextInput {
    /// An input whose text changes call `on_change`.
    pub fn new(
        placeholder: &str,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        on_change: impl Fn(String, &mut Window, &mut App) + 'static,
    ) -> TextInput {
        let state = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder.to_owned()).default_value(value.to_owned()));
        let changes = cx.subscribe_in(&state, window, move |_, state, event: &InputEvent, window, cx| {
            if let InputEvent::Change = event {
                let text = state.read(cx).value().to_string();
                on_change(text, window, cx);
            }
        });
        TextInput { state, text_size: None, color: None, on_key: None, _changes: changes }
    }

    /// An input whose text is `text_size` points.
    pub fn sized(
        placeholder: &str,
        value: &str,
        text_size: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
        on_change: impl Fn(String, &mut Window, &mut App) + 'static,
    ) -> TextInput {
        let mut input = TextInput::new(placeholder, value, window, cx, on_change);
        input.text_size = Some(px(text_size));
        input
    }

    /// Keys the owner takes: return true to keep the input from handling them.
    pub fn on_key(&mut self, handler: impl Fn(InputKey, &mut Window, &mut App) -> bool + 'static) {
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

    /// The text's size (the field's size sets it otherwise).
    pub fn set_text_size(&mut self, size: Pixels) {
        self.text_size = Some(size);
    }

    pub fn set_color(&mut self, color: Hsla) {
        self.color = Some(color);
    }
}

/// Focuses `input`.
pub fn focus_input(input: &Entity<TextInput>, window: &mut Window, cx: &mut App) {
    let state = input.read(cx).state.clone();
    state.update(cx, |state, cx| state.focus(window, cx));
}

fn key_listener<A: Action>(
    handler: Option<KeyHandler>,
    key: impl Fn(&A) -> InputKey + 'static,
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    move |action, window, cx| {
        if let Some(handler) = &handler
            && handler(key(action), window, cx)
        {
            cx.stop_propagation();
        }
    }
}

impl Render for TextInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let handler = self.on_key.clone();
        let size = self.text_size.unwrap_or(crate::Type::Body.size());
        let color = self.color.unwrap_or(crate::colors(cx).foreground);
        div()
            .flex_1()
            .min_w_0()
            .h(size * 1.5)
            .flex()
            .items_center()
            .overflow_hidden()
            .capture_action(key_listener::<MoveUp>(handler.clone(), |_| InputKey::Up))
            .capture_action(key_listener::<MoveDown>(handler.clone(), |_| InputKey::Down))
            .capture_action(key_listener::<MoveLeft>(handler.clone(), |_| InputKey::Left))
            .capture_action(key_listener::<MoveRight>(handler.clone(), |_| InputKey::Right))
            .capture_action(key_listener::<MovePageUp>(handler.clone(), |_| InputKey::PageUp))
            .capture_action(key_listener::<MovePageDown>(handler.clone(), |_| InputKey::PageDown))
            .capture_action(key_listener::<Enter>(handler.clone(), |a: &Enter| InputKey::Enter { secondary: a.secondary, shift: a.shift }))
            .capture_action(key_listener::<Escape>(handler, |_| InputKey::Escape))
            .child(Input::new(&self.state).appearance(false).px_0().py_0().h(size * 1.5).text_size(size).text_color(color))
    }
}
