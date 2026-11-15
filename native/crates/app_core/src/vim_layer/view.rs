//! The Vim layer's state and what it draws over the window: which-key,
//! the sticky modes' hints (resize, media), the `:` prompt and short
//! messages. All on the floating material (`ui::Panel`), with no glow;
//! which-key and the sticky modes are modal (a press outside cancels them,
//! and every key is theirs).

use super::table::{self, Entry, Focus, LEADER, LOCAL_LEADER, Lookup, Table, Token};
use crate::vim_mode::{Answer, PromptKind, VimUi};
use ::ui::StyledExt as _;
use gpui_kit::base::{Root, RootPlugin};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::rc::Rc;
use std::time::Duration;

/// After a prefix other than the leader, which-key waits this long
/// (which-key.nvim's default delay).
const SHOW_AFTER: Duration = Duration::from_millis(200);
/// Keys that are a command and also begin a longer one run the command
/// after this long (Vim's `timeoutlen`, gpui's pending timeout).
const AMBIGUOUS_AFTER: Duration = Duration::from_millis(1000);
/// What a key does in media mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MediaKey {
    /// Run the registry action; `true` leaves the mode first (mute).
    Run(&'static str, bool),
    Leave,
}

/// Media mode's keys (`Space v`): j k (↓ ↑) the pane's volume, h l (← →,
/// `<` `>`) its playback speed, `=` or `0` normal speed, `m` mute and
/// leave, Escape ↵ `q` leave. Anything else: `None`.
pub(super) fn media_key_action(token: &str) -> Option<MediaKey> {
    Some(match token {
        "k" | "up" => MediaKey::Run("audio::PaneVolumeUp", false),
        "j" | "down" => MediaKey::Run("audio::PaneVolumeDown", false),
        "l" | "right" | ">" => MediaKey::Run("audio::FasterPlayback", false),
        "h" | "left" | "<" => MediaKey::Run("audio::SlowerPlayback", false),
        "=" | "0" => MediaKey::Run("audio::NormalPlayback", false),
        "m" => MediaKey::Run("audio::TogglePaneMute", true),
        "escape" | "enter" | "q" => MediaKey::Leave,
        _ => return None,
    })
}

/// What an unbound key in media mode says.
const MEDIA_HELP: &str = "Media mode: j k volume, h l speed, = normal speed, m mute; Esc or ↵ leaves";
/// How long a message stays.
const MESSAGE_FOR: Duration = Duration::from_millis(2500);

/// The window's Vim layer.
pub struct VimLayer {
    /// The keys typed so far of a sequence.
    pending: Vec<Token>,
    /// A count typed before the command (`12` of `12G`), given to the
    /// command's handler (`vim_layer::take_count`).
    count: Option<usize>,
    /// The focused element's stack when the sequence began.
    contexts: Vec<KeyContext>,
    focus: Focus,
    /// The table as installed when the sequence began.
    table: Rc<Table>,
    /// which-key shows.
    shown: bool,
    show_task: Option<Task<()>>,
    exact_task: Option<Task<()>>,
    /// A sticky mode: its keys repeat until Escape (`Space w r`, `Space v`).
    sticky: Option<Sticky>,
    /// The `:` prompt (stage 2's, `vim_mode::VimUi`) and where focus was.
    ui: VimUi,
    origin: Option<FocusHandle>,
    /// A view's own prompt (terminal-normal's `/`), answered by it.
    asker: Option<Rc<dyn Fn(Answer, &mut Window, &mut App)>>,
    /// A short message (an unbound key, a command that can't run here).
    message: Option<(SharedString, bool)>,
    message_task: Option<Task<()>>,
    last_message: Option<String>,
    /// `q:`'s history window or a shell command's output (`vim_layer::open_list`).
    list: Option<List>,
}

/// A mode whose keys repeat until Escape, ↵ or `q`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sticky {
    /// `Space w r`: h j k l resize the pane.
    Resize,
    /// `Space v`: j k the pane's volume, h l its playback speed; `m` mutes
    /// and leaves.
    Media,
}

/// A list over the window's foot: a picker (`q:`, `q/`: choosing a line
/// runs it) or a command's output to read (`:!ls`). Modal, as which-key.
pub(super) struct List {
    title: SharedString,
    items: Vec<SharedString>,
    selected: usize,
    choose: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    scroll: ScrollHandle,
}

/// Rows a list shows at once.
const LIST_ROWS: f32 = 12.;
/// A canvas's own keys which-key shows after the leader.
const OWN_KEYS_SHOWN: usize = 24;

impl RootPlugin for VimLayer {}

/// The count of the command the layer last ran (`12` of `12G`), until its
/// handler takes it.
#[derive(Default)]
pub(super) struct PendingCount(pub Option<usize>);

impl Global for PendingCount {}

fn is_digit(token: &str) -> bool {
    token.len() == 1 && token.chars().all(|c| c.is_ascii_digit())
}

fn count_of(tokens: &[Token]) -> Option<usize> {
    tokens.concat().parse::<usize>().ok().filter(|n| *n > 0)
}

pub(super) fn register(cx: &mut App) {
    Root::register_plugin(cx, |_, _| VimLayer {
        pending: Vec::new(),
        count: None,
        contexts: Vec::new(),
        focus: Focus::Normal,
        table: Rc::default(),
        shown: false,
        show_task: None,
        exact_task: None,
        sticky: None,
        ui: VimUi::default(),
        origin: None,
        asker: None,
        message: None,
        message_task: None,
        last_message: None,
        list: None,
    });
}

pub(super) fn layer(window: &Window, cx: &App) -> Option<Entity<VimLayer>> {
    Root::read(window, cx).plugin::<VimLayer>()
}

impl VimLayer {
    pub(super) fn holds_keys(&self) -> bool {
        !self.pending.is_empty() || self.sticky.is_some() || self.list.is_some()
    }

    pub(super) fn sticky_for_test(&self) -> Option<&'static str> {
        self.sticky.map(|mode| match mode {
            Sticky::Resize => "resize",
            Sticky::Media => "media",
        })
    }

    pub(super) fn own_keys_for_test(&self, cx: &App) -> usize {
        self.own_keys(cx).len()
    }

    pub(super) fn list_for_test(&self) -> Option<(String, Vec<String>, usize)> {
        self.list.as_ref().map(|l| (l.title.to_string(), l.items.iter().map(|i| i.to_string()).collect(), l.selected))
    }

    /// Opens a list (`vim_layer::open_list`).
    pub(super) fn open_list(
        &mut self,
        title: String,
        items: Vec<String>,
        selected: usize,
        choose: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
        cx: &mut Context<Self>,
    ) {
        self.cancel(cx);
        let selected = selected.min(items.len().saturating_sub(1));
        let scroll = ScrollHandle::new();
        scroll.scroll_to_item(selected);
        self.list =
            Some(List { title: title.into(), items: items.into_iter().map(SharedString::from).collect(), selected, choose, scroll });
        cx.notify();
    }

    fn close_list(&mut self, cx: &mut Context<Self>) {
        if self.list.take().is_some() {
            cx.notify();
        }
    }

    /// Chooses row `at` of the picker (closing it first).
    fn choose(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(list) = self.list.take() else { return };
        cx.notify();
        if let (Some(choose), Some(item)) = (list.choose, list.items.get(at)) {
            let item = item.to_string();
            window.defer(cx, move |window, cx| choose(item, window, cx));
        }
    }

    /// A key while a list is open: j k (↓ ↑, ⌃N ⌃P) move, `gg` and `G` go
    /// to the ends, ↵ chooses (or closes the output), Esc and `q` close.
    fn list_key(&mut self, keystroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if keystroke.modifiers.platform {
            self.close_list(cx);
            return false;
        }
        let Some(list) = self.list.as_mut() else { return false };
        let last = list.items.len().saturating_sub(1);
        let token = table::token_of_keystroke(keystroke).unwrap_or_default();
        match token.as_str() {
            "j" | "down" | "ctrl-n" => list.selected = (list.selected + 1).min(last),
            "k" | "up" | "ctrl-p" => list.selected = list.selected.saturating_sub(1),
            "ctrl-d" | "pagedown" => list.selected = (list.selected + LIST_ROWS as usize / 2).min(last),
            "ctrl-u" | "pageup" => list.selected = list.selected.saturating_sub(LIST_ROWS as usize / 2),
            "g" => list.selected = 0,
            "G" => list.selected = last,
            "enter" => {
                let at = list.selected;
                self.choose(at, window, cx);
                return true;
            }
            "escape" | "q" => {
                self.close_list(cx);
                return true;
            }
            _ => return true,
        }
        list.scroll.scroll_to_item(list.selected);
        cx.notify();
        true
    }

    pub(super) fn pending_for_test(&self) -> Option<(String, bool)> {
        (!self.pending.is_empty()).then(|| (table::label(&self.pending), self.shown))
    }

    pub(super) fn message_for_test(&self) -> Option<String> {
        self.last_message.clone()
    }

    pub(super) fn prompt_for_test(&self) -> Option<Entity<::ui::TextInput>> {
        self.ui.prompt.as_ref().map(|p| p.input.clone())
    }

    /// Drops the sequence and which-key.
    pub(super) fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.pending.is_empty() && !self.shown && self.sticky.is_none() {
            return;
        }
        self.pending.clear();
        self.shown = false;
        self.sticky = None;
        self.show_task = None;
        self.exact_task = None;
        cx.notify();
    }

    /// The first keys of a sequence: true when they begin or complete one.
    pub(super) fn start(
        &mut self,
        mut typed: Vec<Token>,
        contexts: Vec<KeyContext>,
        focus: Focus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let table = crate::keymap::vim_table(cx);
        self.count = None;
        let mut empty = table.lookup(&typed, &contexts, focus).is_empty();
        // A count the keys don't use (`3<Space>` from an editor).
        let digits = typed.iter().take_while(|t| is_digit(t)).count();
        if empty && digits > 0 && digits < typed.len() {
            self.count = count_of(&typed[..digits]);
            typed.drain(..digits);
            empty = table.lookup(&typed, &contexts, focus).is_empty();
        }
        // A count begun in a normal view (`1` of `12G`): it waits for the
        // command, even where no key begins with the digit.
        let counting = empty && focus == Focus::Normal && typed.len() == 1 && typed[0] != "0" && is_digit(&typed[0]);
        if empty && !counting {
            self.count = None;
            return false;
        }
        self.table = table;
        self.contexts = contexts;
        self.focus = focus;
        self.shown = false;
        if counting {
            self.pending = typed;
            cx.notify();
            return true;
        }
        self.advance(typed, window, cx);
        true
    }

    /// The keys so far are `typed` (known to begin or complete a sequence).
    fn advance(&mut self, typed: Vec<Token>, window: &mut Window, cx: &mut Context<Self>) {
        let table = self.table.clone();
        let lookup = table.lookup(&typed, &self.contexts, self.focus);
        self.exact_task = None;
        if lookup.next.is_empty() {
            let exact = lookup.exact.cloned();
            self.pending.clear();
            self.shown = false;
            self.show_task = None;
            if let Some(entry) = exact {
                let count = self.count.take();
                self.run(&entry, count, window, cx);
            }
            cx.notify();
            return;
        }
        let leader = typed.len() == 1 && (typed[0] == LEADER || typed[0] == LOCAL_LEADER);
        self.pending = typed;
        if leader {
            // Helix: the leader's popup opens at once.
            self.shown = true;
        } else if !self.shown && self.show_task.is_none() {
            self.show_task = Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(SHOW_AFTER).await;
                let _ = this.update(cx, |this, cx| {
                    this.show_task = None;
                    if !this.pending.is_empty() {
                        this.shown = true;
                        cx.notify();
                    }
                });
            }));
        }
        if let Some(exact) = lookup.exact.cloned() {
            let at = self.pending.clone();
            self.exact_task = Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(AMBIGUOUS_AFTER).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    if this.pending == at {
                        let count = this.count.take();
                        this.cancel(cx);
                        this.run(&exact, count, window, cx);
                    }
                });
            }));
        }
        cx.notify();
    }

    /// A key while the layer holds keys.
    pub(super) fn modal_key(&mut self, keystroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.list.is_some() {
            return self.list_key(keystroke, window, cx);
        }
        match self.sticky {
            Some(Sticky::Resize) => return self.resize_key(keystroke, window, cx),
            Some(Sticky::Media) => return self.media_key(keystroke, window, cx),
            None => {}
        }
        if self.pending.is_empty() {
            return false;
        }
        // ⌘ chords are the ⌘ layer's: they end the sequence and run.
        if keystroke.modifiers.platform {
            self.cancel(cx);
            return false;
        }
        let Some(token) = table::token_of_keystroke(keystroke) else {
            let typed = table::label(&self.pending);
            self.cancel(cx);
            self.say(format!("{typed} … isn’t bound here"), true, window, cx);
            return true;
        };
        match token.as_str() {
            "escape" => self.cancel(cx),
            "backspace" => {
                self.pending.pop();
                if self.pending.is_empty() {
                    self.cancel(cx);
                } else {
                    cx.notify();
                }
            }
            _ => {
                let mut typed = self.pending.clone();
                typed.push(token);
                let digits = typed.iter().take_while(|t| is_digit(t)).count();
                let empty = self.table.lookup(&typed, &self.contexts, self.focus).is_empty();
                if empty && digits == typed.len() && self.focus == Focus::Normal {
                    // More of a count.
                    self.pending = typed;
                    self.shown = false;
                    self.show_task = None;
                    self.exact_task = None;
                    cx.notify();
                    return true;
                }
                if empty
                    && digits > 0
                    && digits < typed.len()
                    && self.count.is_none()
                    && !self.table.lookup(&typed[digits..], &self.contexts, self.focus).is_empty()
                {
                    // A count, then the command (`12G`).
                    self.count = count_of(&typed[..digits]);
                    self.advance(typed.split_off(digits), window, cx);
                    return true;
                }
                if empty {
                    let label = table::label(&typed);
                    self.cancel(cx);
                    self.say(format!("{label} isn’t bound here"), true, window, cx);
                } else {
                    self.advance(typed, window, cx);
                }
            }
        }
        true
    }

    /// Runs a completed sequence's command on the focused element, as its
    /// key would; says so when it can't run here.
    fn run(&mut self, entry: &Entry, count: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = entry.action.as_deref() else { return };
        let action = match cx.build_action(name, None) {
            Ok(action) => action,
            Err(error) => {
                log::error!("vim layer: {name}: {error}");
                return;
            }
        };
        if !super::available(action.as_ref(), window, cx) {
            let title = entry.title.unwrap_or(name);
            self.say(format!("{title} doesn’t work here"), true, window, cx);
            return;
        }
        log::info!(
            "vim layer: {}{} → {}",
            count.map(|c| c.to_string()).unwrap_or_default(),
            table::label(&entry.tokens),
            entry.id.unwrap_or(name)
        );
        // The handler reads it when it runs (dispatch is deferred).
        cx.set_global(PendingCount(count));
        window.dispatch_action(action, cx);
        // Gone after the handler ran (deferred effects run in order), so a
        // later key of the same action never sees it.
        cx.defer(|cx| cx.set_global(PendingCount(None)));
    }

    /// Shows a short message.
    fn say(&mut self, text: String, error: bool, window: &mut Window, cx: &mut Context<Self>) {
        log::info!("vim layer: {text}");
        self.last_message = Some(text.clone());
        self.message = Some((text.into(), error));
        self.message_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(MESSAGE_FOR).await;
            let _ = this.update(cx, |this, cx| {
                this.message = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    // ---- sticky modes ----

    pub(super) fn start_sticky(&mut self, mode: Sticky, cx: &mut Context<Self>) {
        self.pending.clear();
        self.shown = false;
        self.sticky = Some(mode);
        cx.notify();
    }

    fn leave_sticky(&mut self, cx: &mut Context<Self>) {
        self.sticky = None;
        cx.notify();
    }

    fn resize_key(&mut self, keystroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if keystroke.modifiers.platform {
            return false;
        }
        let token = table::token_of_keystroke(keystroke).unwrap_or_default();
        let id = match token.as_str() {
            "h" | "left" | "<" => "pane::Narrower",
            "l" | "right" | ">" => "pane::Wider",
            "j" | "down" | "+" => "pane::Taller",
            "k" | "up" | "-" => "pane::Shorter",
            "escape" | "enter" | "q" => {
                self.leave_sticky(cx);
                return true;
            }
            _ => {
                self.say("Resize mode: h j k l or the arrows; Esc or ↵ leaves".into(), false, window, cx);
                return true;
            }
        };
        if !super::run_first(&[id], window, cx) {
            self.say("This pane can’t be resized".into(), true, window, cx);
        }
        true
    }

    /// Media mode (`Space v`): the focused pane's volume and playback
    /// speed, each key repeatable; `m` mutes and leaves.
    fn media_key(&mut self, keystroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if keystroke.modifiers.platform {
            return false;
        }
        let token = table::token_of_keystroke(keystroke).unwrap_or_default();
        let (id, leaves) = match media_key_action(&token) {
            Some(MediaKey::Run(id, leaves)) => (id, leaves),
            Some(MediaKey::Leave) => {
                self.leave_sticky(cx);
                return true;
            }
            None => {
                self.say(MEDIA_HELP.into(), false, window, cx);
                return true;
            }
        };
        if leaves {
            self.leave_sticky(cx);
        }
        if !super::run_first(&[id], window, cx) {
            let unsupported = if id.contains("Playback") { "Nothing here plays at another speed" } else { "This pane has no volume" };
            self.say(unsupported.into(), true, window, cx);
        }
        true
    }

    // ---- the `:` prompt ----

    pub(super) fn open_command_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel(cx);
        self.origin = window.focused(cx);
        let layer = cx.weak_entity();
        self.ui.open_prompt(
            PromptKind::Command,
            "",
            move |answer, window, cx| {
                let _ = layer.update(cx, |layer, cx| layer.answer(answer, window, cx));
            },
            window,
            cx,
        );
        cx.notify();
    }

    /// A prompt a view answers itself (`vim_layer::open_prompt`).
    pub(super) fn open_view_prompt(
        &mut self,
        kind: PromptKind,
        asker: Rc<dyn Fn(Answer, &mut Window, &mut App)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel(cx);
        self.origin = None;
        self.asker = Some(asker);
        let layer = cx.weak_entity();
        self.ui.open_prompt(
            kind,
            "",
            move |answer, window, cx| {
                let _ = layer.update(cx, |layer, cx| layer.answer(answer, window, cx));
            },
            window,
            cx,
        );
        cx.notify();
    }

    /// Shows a message for a view (terminal-normal's `E486`).
    pub(super) fn say_for(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let error = text.starts_with('E') || text.starts_with("No ");
        self.say(text, error, window, cx);
    }

    fn answer(&mut self, answer: Answer, window: &mut Window, cx: &mut Context<Self>) {
        self.ui.prompt = None;
        if let Some(asker) = self.asker.take() {
            cx.notify();
            asker(answer, window, cx);
            return;
        }
        if let Some(origin) = self.origin.take() {
            window.focus(&origin, cx);
        }
        cx.notify();
        let Answer::Submit(_, line) = answer else { return };
        let Some(registry) = crate::keymap::registry(cx) else { return };
        match super::command::resolve(&line, &registry) {
            Ok(ids) if ids.is_empty() => {}
            Ok(ids) => {
                if !super::run_first(&ids, window, cx) {
                    self.say(format!(":{} doesn’t work here", line.trim()), true, window, cx);
                }
            }
            Err(error) => self.say(error, true, window, cx),
        }
    }

    // ---- drawing ----

    fn which_key(&self, viewport: Size<Pixels>, cx: &App) -> AnyElement {
        let c = ::ui::colors(cx);
        let lookup: Lookup = self.table.lookup(&self.pending, &self.contexts, self.focus);
        let mut prefix = self.pending.clone();
        if prefix.first().is_some_and(|t| t == LOCAL_LEADER) {
            prefix[0] = LEADER.to_owned();
        }
        let title = match self.table.group(&prefix) {
            Some(group) => format!("{}  {group}", table::label(&self.pending)),
            None => table::label(&self.pending),
        };
        let rows: Vec<AnyElement> = lookup
            .next
            .iter()
            .map(|next| {
                let group = next.entry.is_none() || next.members > 1;
                let text: SharedString = match (group, next.entry) {
                    (false, Some(entry)) => entry.title.unwrap_or("").into(),
                    _ => format!("+{}", next.group.unwrap_or(if next.members == 1 { "1 key" } else { "keys" })).into(),
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .w(px(220.))
                    .h(px(22.))
                    .min_w_0()
                    .child(
                        div()
                            .w(px(44.))
                            .flex_none()
                            .text_right()
                            .font_family(::ui::MONO)
                            .text_color(c.foreground)
                            .child(table::token_label(&next.token)),
                    )
                    .child(div().text_color(c.muted_foreground).child("→"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .when(group, |d| d.text_color(c.accent))
                            .when(!group, |d| d.text_color(c.foreground))
                            .child(text),
                    )
                    .into_any_element()
            })
            .collect();
        let width = (viewport.width - px(48.)).min(px(720.)).max(px(240.));
        // After the leader in a canvas: the keys it reads itself (the
        // registry's display-only entries, `keymap::display`).
        let own = self.own_keys(cx);
        let more = own.len().saturating_sub(OWN_KEYS_SHOWN);
        let own_rows: Vec<AnyElement> = own
            .into_iter()
            .take(OWN_KEYS_SHOWN)
            .map(|(keys, title)| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .w(px(220.))
                    .h(px(22.))
                    .min_w_0()
                    .child(div().w(px(44.)).flex_none().text_right().font_family(::ui::MONO).text_color(c.foreground).child(keys))
                    .child(div().text_color(c.muted_foreground).child("→"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_color(c.foreground)
                            .child(title),
                    )
                    .into_any_element()
            })
            .collect();
        let own_block = (!own_rows.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .pt(px(6.))
                .border_t_1()
                .border_color(c.floating_edge())
                .child(div().text_style(::ui::Type::Caption).text_color(c.muted_foreground).child(if more > 0 {
                    format!("This view’s own keys ({more} more: Space ? lists them all)")
                } else {
                    "This view’s own keys".to_owned()
                }))
                .child(div().flex().flex_wrap().gap_x(px(12.)).gap_y(px(2.)).text_style(::ui::Type::Small).children(own_rows))
        });
        let panel = ::ui::Panel::popover()
            .w(width)
            .p(px(10.))
            .gap(px(8.))
            .child(div().flex().items_center().gap(px(8.)).text_style(::ui::Type::BodyStrong).child(title))
            .child(div().flex().flex_wrap().gap_x(px(12.)).gap_y(px(2.)).text_style(::ui::Type::Small).children(rows))
            .children(own_block)
            .child(div().text_style(::ui::Type::Caption).text_color(c.muted_foreground).child("Esc cancels · ⌫ goes back"));
        self.bottom(panel.into_any_element(), viewport)
    }

    /// The focused view's own keys (a canvas's, `keymap::display`), as
    /// which-key lists them after the leader: (keys, title).
    pub(super) fn own_keys(&self, cx: &App) -> Vec<(String, &'static str)> {
        let leader = self.pending.len() == 1 && (self.pending[0] == LEADER || self.pending[0] == LOCAL_LEADER);
        if !leader {
            return Vec::new();
        }
        let Some(registry) = crate::keymap::registry(cx) else { return Vec::new() };
        registry
            .actions
            .iter()
            .filter(|a| a.display_only() && crate::keymap::works_in(a, crate::keymap::Mode::Vim, &self.contexts))
            .filter_map(|a| a.binds.first().map(|b| (crate::keymap::keys::label(b.keys), a.title)))
            .collect()
    }

    fn sticky_hint(&self, mode: Sticky, viewport: Size<Pixels>, cx: &App) -> AnyElement {
        let c = ::ui::colors(cx);
        let (badge, keys) = match mode {
            Sticky::Resize => ("RESIZE", "h narrower · l wider · j taller · k shorter"),
            Sticky::Media => ("MEDIA", "j k volume · h l speed · = normal speed · m mute"),
        };
        let panel = ::ui::Panel::popover()
            .p(px(10.))
            .flex_row()
            .items_center()
            .gap(px(12.))
            .text_style(::ui::Type::Small)
            .child(::ui::Badge::new(badge).tone(::ui::Tone::Warning))
            .child(div().text_color(c.foreground).child(keys))
            .child(div().text_color(c.muted_foreground).child("Esc or ↵ leaves"));
        // Above the messages the keys say ("Volume 70%"), which sit 40 px up.
        self.bottom_at(panel.into_any_element(), viewport, px(84.))
    }

    fn prompt(&self, viewport: Size<Pixels>, cx: &App) -> Option<AnyElement> {
        let prompt = self.ui.prompt.as_ref()?;
        let c = ::ui::colors(cx);
        let width = (viewport.width - px(48.)).min(px(560.)).max(px(240.));
        let panel = ::ui::Panel::popover()
            .w(width)
            .px(px(10.))
            .py(px(6.))
            .flex_row()
            .items_center()
            .gap(px(6.))
            .child(div().font_family(::ui::MONO).text_color(c.foreground).child(prompt.kind.sigil()))
            .child(div().flex_1().min_w_0().font_family(::ui::MONO).child(prompt.input.clone()));
        Some(self.bottom(panel.into_any_element(), viewport))
    }

    fn list_panel(&self, viewport: Size<Pixels>, cx: &mut Context<Self>) -> Option<AnyElement> {
        let list = self.list.as_ref()?;
        let c = ::ui::colors(cx);
        let picker = list.choose.is_some();
        let rows: Vec<AnyElement> = list
            .items
            .iter()
            .enumerate()
            .map(|(row, item)| {
                let line = div().font_family(::ui::MONO).whitespace_nowrap().child(item.clone());
                if picker {
                    ::ui::MenuRow::new(("vim-list-row", row), item.clone())
                        .active(row == list.selected)
                        .on_click(cx.listener(move |this, _, window, cx| this.choose(row, window, cx)))
                        .into_any_element()
                } else {
                    div()
                        .id(("vim-list-row", row))
                        .px(px(8.))
                        .h(px(20.))
                        .flex()
                        .items_center()
                        .when(row == list.selected, |d| d.bg(c.floating_selected()))
                        .text_color(c.foreground)
                        .child(line)
                        .into_any_element()
                }
            })
            .collect();
        let empty = rows.is_empty();
        let width = (viewport.width - px(48.)).min(px(720.)).max(px(240.));
        let hint = if picker { "↑↓ or j k choose · ↵ runs · Esc closes" } else { "j k scroll · ↵ or Esc closes" };
        let panel = ::ui::Panel::popover()
            .w(width)
            .p(px(8.))
            .gap(px(6.))
            .child(div().px(px(4.)).text_style(::ui::Type::BodyStrong).text_color(c.foreground).child(list.title.clone()))
            .child(
                div()
                    .id("vim-list")
                    .max_h(px(28. * LIST_ROWS))
                    .overflow_y_scroll()
                    .track_scroll(&list.scroll)
                    .text_style(::ui::Type::Small)
                    .children(rows)
                    .when(empty, |d| {
                        d.child(div().px(px(8.)).text_color(c.muted_foreground).child(if picker {
                            "No history yet"
                        } else {
                            "(no output)"
                        }))
                    }),
            )
            .child(div().px(px(4.)).text_style(::ui::Type::Caption).text_color(c.muted_foreground).child(hint));
        Some(self.bottom(panel.into_any_element(), viewport))
    }

    fn message_panel(&self, viewport: Size<Pixels>, cx: &App) -> Option<AnyElement> {
        let (text, error) = self.message.clone()?;
        let c = ::ui::colors(cx);
        let panel = ::ui::Panel::popover()
            .max_w((viewport.width - px(48.)).min(px(720.)).max(px(200.)))
            .px(px(10.))
            .py(px(6.))
            .text_style(::ui::Type::Small)
            .text_color(if error { c.danger } else { c.foreground })
            .child(text);
        let at = point((viewport.width / 2.).max(px(0.)), viewport.height - px(40.));
        Some(
            deferred(anchored().anchor(Anchor::BottomCenter).position(at).snap_to_window_with_margin(px(8.)).child(panel))
                .with_priority(4)
                .into_any_element(),
        )
    }

    /// `panel` at the window's foot, centred (the scrim under it takes
    /// presses elsewhere).
    fn bottom(&self, panel: AnyElement, viewport: Size<Pixels>) -> AnyElement {
        self.bottom_at(panel, viewport, px(40.))
    }

    /// `panel` centred `above` the window's foot.
    fn bottom_at(&self, panel: AnyElement, viewport: Size<Pixels>, above: Pixels) -> AnyElement {
        let layer = div()
            .w(viewport.width)
            .h(viewport.height)
            .flex()
            .flex_col()
            .justify_end()
            .items_center()
            .pb(above)
            .child(div().id("vim-layer-panel").occlude().child(panel));
        deferred(anchored().position(point(px(0.), px(0.))).child(layer)).with_priority(4).into_any_element()
    }
}

impl Render for VimLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let which_key = (self.shown && !self.pending.is_empty()).then(|| self.which_key(viewport, cx));
        let sticky = self.sticky.map(|mode| self.sticky_hint(mode, viewport, cx));
        let prompt = self.prompt(viewport, cx);
        let message = self.message_panel(viewport, cx);
        let list = self.list_panel(viewport, cx);
        let modal = which_key.is_some() || sticky.is_some() || prompt.is_some() || list.is_some();
        div()
            .id("vim-layer")
            .when(modal, |d| {
                // A press outside the popup cancels it (which-key, resize
                // mode, the prompt): the overlay takes all input.
                d.child(
                    deferred(anchored().position(point(px(0.), px(0.))).child(
                        div().id("vim-layer-scrim").w(viewport.width).h(viewport.height).occlude().on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                if this.ui.prompt.is_some() {
                                    this.answer(Answer::Cancel, window, cx);
                                }
                                this.close_list(cx);
                                this.cancel(cx);
                            }),
                        ),
                    ))
                    .with_priority(3),
                )
            })
            .children(which_key)
            .children(sticky)
            .children(prompt)
            .children(list)
            .children(message)
    }
}
