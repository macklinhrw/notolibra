//! The app's Vim layer (docs/keymaps.md → The app's Vim layer; stage 3a,
//! November 3, 2026): Vim mode's keys for the whole app, outside the text
//! editors' own engine.
//!
//! - **What it binds.** Every registry `.vim(..)` and `.vim_in(..)` key and
//!   `keymap.json`'s `"mode": "vim"` keys without ⌘ (`keymap::Planned::vim_layer`).
//!   gpui binds none of them: [`Table::lookup`] matches them here, with
//!   gpui's own context predicates and precedence.
//! - **Where they fire.** Only with normal-mode focus inside the pane
//!   workspace ([`table::classify`]): never in insert mode, a text field,
//!   the terminal or a page, where only ⌘ keys and Escape reach the app.
//!   Views that read their own letters (canvases, Feeds, Learn) get only
//!   `\`, ⌃W, ⌃hjkl and `:`.
//! - **How keys arrive.** `vim_mode`'s keystroke interceptor, before gpui's
//!   bindings: from a text editor, the keys its engine passes on
//!   ([`passed`]); from any other focus, the key itself ([`key`]); and,
//!   while a sequence is pending or resize mode is on, every key
//!   ([`modal_key`]), so the editor never sees the `l` of ⌃W l.
//! - **which-key** ([`view`]): at once after the leader (Helix), 200 ms
//!   after any other prefix (which-key's default), listing the next keys
//!   with the registry's titles and the group names of
//!   `keymap::defaults::vim_groups`. Modal; Escape or a key nothing binds
//!   cancels it (the latter with a message).
//! - **Resize mode** (`Space w r`): h j k l and the arrows resize until
//!   Escape or Enter (i3's and Zellij's resize modes).
//! - **Media mode** (`Space v`): j k the focused pane's volume and h l its
//!   playback speed until Escape or Enter; `m` mutes and leaves.
//! - **`:`** ([`command`]) in panes: a one-line prompt running app commands.

pub mod command;
pub mod table;
mod view;

pub use table::{Focus, Table, Token, keys_label};

use editor_core::vim::Key;
use gpui_kit::*;

actions!(vim_layer, [CommandLine, ResizeMode, MediaMode, EnterText]);

/// Mounts the layer's view (which-key, the prompt, messages) over every
/// window.
pub fn init(cx: &mut App) {
    view::register(cx);
}

/// The keymap was installed again (mode switched, keymap.json read): any
/// pending sequence is dropped (`keymap::install`).
pub fn keymap_changed(cx: &mut App) {
    for window in cx.windows() {
        let _ = window.update(cx, |_, window, cx| {
            if let Some(layer) = view::layer(window, cx) {
                layer.update(cx, |layer, cx| layer.cancel(cx));
            }
        });
    }
}

/// Whether the layer holds every key: a sequence is pending, which-key or
/// resize mode is open.
pub fn holds_keys(window: &Window, cx: &App) -> bool {
    view::layer(window, cx).is_some_and(|layer| layer.read(cx).holds_keys())
}

/// A key while the layer holds keys ([`holds_keys`]): true when it took
/// it (it takes all but ⌘ chords, which cancel the sequence).
pub fn modal_key(keystroke: &Keystroke, window: &mut Window, cx: &mut App) -> bool {
    let Some(layer) = view::layer(window, cx) else { return false };
    layer.update(cx, |layer, cx| layer.modal_key(keystroke, window, cx))
}

/// A key with focus on anything but a text editor's engine (Files, a PDF,
/// a pane whose text Escape left): true when the layer took it.
pub fn key(keystroke: &Keystroke, window: &mut Window, cx: &mut App) -> bool {
    if keystroke.modifiers.platform {
        return false;
    }
    let Some(token) = table::token_of_keystroke(keystroke) else { return false };
    let contexts = window.context_stack();
    let focus = table::classify(&contexts);
    if focus == Focus::Text {
        return false;
    }
    // A canvas pans while Space is held: it opens the leader on a tap.
    if token == table::LEADER && table::taps_for_leader(&contexts) {
        return false;
    }
    let Some(layer) = view::layer(window, cx) else { return false };
    layer.update(cx, |layer, cx| layer.start(vec![token], contexts, focus, window, cx))
}

/// Space tapped on a canvas (released quickly, the pointer still): the
/// leader, as Space is in every other pane. True when which-key opened.
pub fn leader(window: &mut Window, cx: &mut App) -> bool {
    if !crate::vim_mode::enabled(cx) {
        return false;
    }
    let contexts = window.context_stack();
    let focus = table::classify(&contexts);
    if focus == Focus::Text {
        return false;
    }
    let Some(layer) = view::layer(window, cx) else { return false };
    layer.update(cx, |layer, cx| layer.start(vec![table::LEADER.to_owned()], contexts, focus, window, cx))
}

/// ⌃Space: the leader from any focus, text included (the terminal, a
/// field, insert mode), where Space types a space (Macklin, November 4,
/// 2026: a terminal was "a dead end"). True when which-key opened.
pub fn leader_from_anywhere(window: &mut Window, cx: &mut App) -> bool {
    if !crate::vim_mode::enabled(cx) {
        return false;
    }
    let contexts = window.context_stack();
    let Some(layer) = view::layer(window, cx) else { return false };
    layer.update(cx, |layer, cx| layer.start(vec![table::LEADER.to_owned()], contexts, Focus::Normal, window, cx))
}

/// How long a press of Space on a canvas may last and still be a tap
/// (the leader) rather than a hold (pan).
pub const TAP: std::time::Duration = std::time::Duration::from_millis(300);

/// Keys a text editor's engine passed to the app (Space, ⌃W, ⌃hjkl, `gt`
/// with its count, an unbound letter), from normal or visual mode: true
/// when the layer took them. The engine is the judge of the mode here, so
/// the rendered frame's `vim_mode` (a frame behind) doesn't matter.
pub fn passed(keys: &[Key], window: &mut Window, cx: &mut App) -> bool {
    let tokens: Option<Vec<Token>> = keys.iter().map(table::token_of_key).collect();
    let Some(tokens) = tokens.filter(|t| !t.is_empty()) else { return false };
    let contexts = window.context_stack();
    let Some(layer) = view::layer(window, cx) else { return false };
    layer.update(cx, |layer, cx| layer.start(tokens, contexts, Focus::Normal, window, cx))
}

/// The count typed before the Vim key that is running now (`12` of `12G`
/// in a reader), once: the handler of a layer command reads it.
pub fn take_count(cx: &mut App) -> Option<usize> {
    cx.try_global::<view::PendingCount>()?;
    cx.global_mut::<view::PendingCount>().0.take()
}

/// Opens the `:` prompt (the `vim::CommandLine` action, from `:` in a pane
/// or the Commands palette).
pub fn open_command_line(window: &mut Window, cx: &mut App) {
    if let Some(layer) = view::layer(window, cx) {
        layer.update(cx, |layer, cx| layer.open_command_line(window, cx));
    }
}

/// Opens the layer's one-line prompt for a view that answers it itself
/// (terminal-normal's `/` and `?`): `answer` hears Enter's text or Escape,
/// and puts focus back where it wants it.
pub fn open_prompt(
    kind: crate::vim_mode::PromptKind,
    answer: impl Fn(crate::vim_mode::Answer, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(layer) = view::layer(window, cx) {
        let answer: std::rc::Rc<dyn Fn(crate::vim_mode::Answer, &mut Window, &mut App)> = std::rc::Rc::new(answer);
        layer.update(cx, |layer, cx| layer.open_view_prompt(kind, answer, window, cx));
    }
}

/// A short message at the window's foot, as the layer's own (`E486: …`).
pub fn say(text: &str, window: &mut Window, cx: &mut App) {
    if let Some(layer) = view::layer(window, cx) {
        layer.update(cx, |layer, cx| layer.say_for(text.to_owned(), window, cx));
    }
}

/// Opens a list over the window's foot, modal as which-key: a picker when
/// `choose` is given (`q:`'s history: ↵ hands it the chosen line), else
/// text to read (a shell command's output). `selected` is the row lit
/// first.
pub fn open_list(
    title: &str,
    items: Vec<String>,
    selected: usize,
    choose: Option<std::rc::Rc<dyn Fn(String, &mut Window, &mut App)>>,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(layer) = view::layer(window, cx) {
        layer.update(cx, |layer, cx| layer.open_list(title.to_owned(), items, selected, choose, cx));
    }
}

/// How many of the focused canvas's own keys which-key lists, for
/// verification runs.
pub fn own_keys_for_test(window: &Window, cx: &App) -> usize {
    view::layer(window, cx).map(|layer| layer.read(cx).own_keys_for_test(cx)).unwrap_or(0)
}

/// The open list's title, rows and lit row, for verification runs.
pub fn list_for_test(window: &Window, cx: &App) -> Option<(String, Vec<String>, usize)> {
    view::layer(window, cx).and_then(|layer| layer.read(cx).list_for_test())
}

/// Starts resize mode (`Space w r`).
pub fn start_resize(window: &mut Window, cx: &mut App) {
    if let Some(layer) = view::layer(window, cx) {
        layer.update(cx, |layer, cx| layer.start_sticky(view::Sticky::Resize, cx));
    }
}

/// Starts media mode (`Space v`): the focused pane's volume and speed.
pub fn start_media(window: &mut Window, cx: &mut App) {
    if let Some(layer) = view::layer(window, cx) {
        layer.update(cx, |layer, cx| layer.start_sticky(view::Sticky::Media, cx));
    }
}

/// The sticky mode on (`"resize"`, `"media"`), for verification runs.
pub fn sticky_for_test(window: &Window, cx: &App) -> Option<&'static str> {
    view::layer(window, cx).and_then(|layer| layer.read(cx).sticky_for_test())
}

/// Runs the app command an editor's `:` line names (`:split` from a
/// note): true when it named one, ran or not; false leaves the line to
/// the editor's engine. A command that can't run here says so in `error`.
pub fn editor_command(line: &str, window: &mut Window, cx: &mut App, error: &mut Option<String>) -> bool {
    let Some(registry) = crate::keymap::registry(cx) else { return false };
    let Some(ids) = command::for_editor(line, &registry) else { return false };
    if !run_first(&ids, window, cx) {
        *error = Some(format!("E492: :{} doesn’t work here", line.trim().trim_start_matches(':')));
    }
    true
}

/// Dispatches the first of `ids` the focus path can run; false when none can.
pub fn run_first(ids: &[&str], window: &mut Window, cx: &mut App) -> bool {
    let Some(registry) = crate::keymap::registry(cx) else { return false };
    for id in ids {
        let Some(action) = registry.get(id) else { continue };
        let Ok(built) = cx.build_action(action.action, None) else { continue };
        if available(built.as_ref(), window, cx) {
            log::info!("vim layer: {id}");
            window.dispatch_action(built, cx);
            return true;
        }
    }
    false
}

/// Whether the focus path, or the app (`cx.on_action`, as ⌘? and Quit
/// are handled), can run `action`.
pub fn available(action: &dyn gpui_kit::Action, window: &Window, cx: &App) -> bool {
    window.is_action_available(action, cx) || window.available_actions(cx).iter().any(|a| a.partial_eq(action))
}

/// The which-key state, for verification runs: the pending keys' label and
/// whether the popup shows.
pub fn which_key_for_test(window: &Window, cx: &App) -> Option<(String, bool)> {
    let layer = view::layer(window, cx)?;
    let layer = layer.read(cx);
    layer.pending_for_test()
}

/// The last message the layer showed, for verification runs.
pub fn message_for_test(window: &Window, cx: &App) -> Option<String> {
    view::layer(window, cx).and_then(|layer| layer.read(cx).message_for_test())
}

/// The `:` prompt's field while open, for verification runs.
pub fn prompt_for_test(window: &Window, cx: &App) -> Option<Entity<::ui::TextInput>> {
    view::layer(window, cx).and_then(|layer| layer.read(cx).prompt_for_test())
}

#[cfg(test)]
mod tests;
