//! The chat's keys (docs/native-chat.md, October 28, 2026; T3 Code
//! `125b619`, behaviour only: `packages/shared/src/keybindings.ts`,
//! `packages/contracts/src/keybindings.ts`, `apps/web/src/keybindings.ts`,
//! `Sidebar.tsx` / `Sidebar.logic.ts`'s `resolveAdjacentThreadId`,
//! `chat/composerShortcuts.ts`, `ChatComposer.tsx`'s `openControl`).
//!
//! All bound in the `ChatPane` context, so they work while the chat (its
//! composer, timeline or list) has focus and nowhere else:
//!
//! | T3 command | T3 key | Here |
//! |---|---|---|
//! | `chat.new` | ⌘N | ⌘N (takes New note's key inside the chat, as Zed's agent panel does) |
//! | `thread.previous` / `thread.next` | ⇧⌘[ / ⇧⌘] | the same (no app binding) |
//! | `modelPicker.toggle` | ⇧⌘M | ⌥⌘/ (⇧⌘M maximizes the pane everywhere; Zed's model selector key) |
//! | `composer.effort` | ⇧⌘E | the same: the traits menu, at the effort |
//! | `composer.mode` | ⇧⌘A | the same: the permissions menu |
//! | `thread.jump.1`–`9` | ⌘1–9 | ⌥⌘1–9 (⌘1–9 show the workspace's tabs) |
//! | `thread.copyReference` | ⇧⌘C | the same: Copy link |
//! | `thread.settle` | ⇧⌘S | the same: Settle or Un-settle |
//! | `thread.pin` | ⇧⌘P | ⌥⌘P (⇧⌘P opens Commands) |
//! | `sidebar.toggle` | ⌘B | ⌥⌘B (⌘B is bold in the composer) |
//! | rename (F2 in the sidebar) | F2 | F2: the list's row, or the shown chat in the header |
//! | `composer.sendAlternate` | ⌘↩ | the same (`follow_up`) |
//! | paste as text | ⇧⌘V | the same (`paste`) |
//!
//! (November 4, 2026; T3 Code `67eebaca2`, `packages/shared/src/keybindings.ts`.)
//!
//! T3 has no effort up/down keys. In the traits and permissions menus ↑↓
//! move, ↵ chooses and Esc closes. Typing or pasting while the chat itself
//! has focus (not one of its inputs: after a click in the timeline) goes
//! to the composer, as T3's chat view does.

use super::*;
use gpui_kit::actions;

actions!(
    chat_keys,
    [
        NewChatKey,
        PreviousChat,
        NextChat,
        ToggleModelPicker,
        OpenEffortMenu,
        OpenPermissionsMenu,
        JumpToChat1,
        JumpToChat2,
        JumpToChat3,
        JumpToChat4,
        JumpToChat5,
        JumpToChat6,
        JumpToChat7,
        JumpToChat8,
        JumpToChat9,
        PasteIntoComposer,
        PasteAsText,
        StashPrompt,
        UndoListAction,
        CopyChatLink,
        SettleChat,
        PinChat,
        RenameChat,
        MarkChatUnread,
        ToggleChatList,
        FocusChatList
    ]
);

/// A row of the traits or permissions menu.
pub(super) struct Choice {
    pub heading: String,
    pub id: SharedString,
    pub label: String,
    pub detail: Option<String>,
    pub checked: bool,
    pub patch: SettingsPatch,
}

impl ChatPane {
    /// The modes this chat's provider takes: Auto only where its CLI has it.
    pub(super) fn offered_modes(&self, cx: &App) -> Vec<RuntimeMode> {
        let provider = self.settings(cx).provider();
        let version = self.hub.read(cx).service.status(provider).version.clone();
        RuntimeMode::ALL
            .into_iter()
            .filter(|m| *m != RuntimeMode::Auto || chat_model::models::auto_supported(provider, version.as_deref()))
            .collect()
    }

    /// What the model picker's docked effort column and footer show.
    pub(super) fn picker_dock(&self, cx: &App) -> crate::chat::model_picker::Dock {
        let settings = self.settings(cx);
        let provider = settings.provider();
        let status = self.hub.read(cx).service.status(provider);
        let model = chat_model::models::chosen(&settings, &status.models).cloned();
        let model_label = model.as_ref().map(|m| m.label.clone()).or(settings.model.clone()).unwrap_or_else(|| "Choose model".into());
        let width = self.content_width();
        crate::chat::model_picker::Dock {
            model_label,
            traits: chat_model::models::traits(provider, &settings, model.as_ref()),
            modes: self.offered_modes(cx),
            mode: self.shown_mode(settings.mode, cx),
            share: self.shares_workspace(),
            share_preview: self
                .workspace_state(cx)
                .map(|state| if state.chars().count() > 600 { format!("{}…", state.chars().take(600).collect::<String>()) } else { state }),
            agent: provider.name(),
            // 552 px of popup and the composer's margins.
            stacked: width < 568.,
            max_width: (width - 8.).max(240.),
        }
    }

    /// ⇧⌘E: the model picker, keys on its effort column (T3's
    /// `composer.effort`, which opens the docked picker on the levels).
    pub(super) fn open_effort(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.picker.read(cx).is_open() {
            self.toggle_picker(window, cx);
        } else if self.picker.read(cx).effort_focused() {
            self.picker.update(cx, |picker, cx| picker.close(cx));
            window.focus(&self.composer.focus_handle(cx), cx);
            return;
        }
        self.picker.update(cx, |picker, cx| picker.focus_effort(cx));
    }

    /// The mode the chat runs in (Auto where the CLI lacks it is Edit vault).
    fn shown_mode(&self, mode: RuntimeMode, cx: &App) -> RuntimeMode {
        let provider = self.settings(cx).provider();
        chat_model::models::effective_mode(mode, provider, self.hub.read(cx).service.status(provider).version.as_deref())
    }

    /// The open menu's rows: the permissions. (The model's traits moved
    /// into the model picker's effort column, after T3 Code 67eebaca2.)
    pub(super) fn menu_choices(&self, _menu: Menu, cx: &App) -> Vec<Choice> {
        let settings = self.settings(cx);
        let mut choices = Vec::new();
        let current = self.shown_mode(settings.mode, cx);
        for mode in self.offered_modes(cx) {
            choices.push(Choice {
                heading: "Permissions".into(),
                id: SharedString::from(format!("mode-{}", mode.label())),
                label: mode.label().into(),
                detail: Some(mode.description().into()),
                checked: current == mode,
                patch: SettingsPatch { mode: Some(mode), ..Default::default() },
            });
        }
        choices
    }

    /// Opens a menu (closing it if it is open), marking the row the key
    /// is about: the effort's value, or the mode.
    pub(super) fn open_menu(&mut self, menu: Menu, cx: &mut Context<Self>) {
        if self.menu == Some(menu) {
            self.menu = None;
            cx.notify();
            return;
        }
        self.picker.update(cx, |picker, cx| picker.close(cx));
        let choices = self.menu_choices(menu, cx);
        self.composing.menu_highlight = choices.iter().position(|c| c.checked).or((!choices.is_empty()).then_some(0));
        self.menu = Some(menu);
        cx.notify();
    }

    /// ↑↓ ↵ and Esc in an open menu.
    fn controls_menu_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let modifiers = event.keystroke.modifiers;
        if modifiers.platform || modifiers.control || modifiers.alt {
            return false;
        }
        self.controls_menu_step(event.keystroke.key.as_str(), cx)
    }

    /// The menu's keys, from a key press or the composer's own actions for
    /// them (bindings run before key listeners, so the composer's ↑↓↵ Esc
    /// arrive as actions).
    fn controls_menu_step(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        // The prompt stash's menu (`stash`) takes them first.
        if self.stash_menu_key(key, cx) {
            return true;
        }
        let Some(menu) = self.menu else { return false };
        let count = self.menu_choices(menu, cx).len();
        let at = self.composing.menu_highlight;
        match key {
            "up" if count > 0 => self.composing.menu_highlight = Some(at.map_or(count - 1, |i| (i + count - 1) % count)),
            "down" if count > 0 => self.composing.menu_highlight = Some(at.map_or(0, |i| (i + 1) % count)),
            "enter" => {
                if let Some(choice) = at.and_then(|i| self.menu_choices(menu, cx).into_iter().nth(i)) {
                    self.configure(choice.patch, cx);
                } else {
                    self.menu = None;
                }
            }
            "escape" => self.menu = None,
            _ => return false,
        }
        cx.notify();
        true
    }

    /// The chats as the list orders them; with the chat shown, the one
    /// before or after it (T3 doesn't wrap; from a new chat, ⇧⌘] is the
    /// first and ⇧⌘[ the last).
    fn step_chat(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.visible_chat_ids(cx);
        let target = match self.thread.as_ref().filter(|id| self.record(cx).is_some_and(|r| !r.messages.is_empty()) || ids.contains(id)) {
            None => {
                if forward {
                    ids.first()
                } else {
                    ids.last()
                }
            }
            Some(current) => ids
                .iter()
                .position(|id| id == current)
                .and_then(|at| if forward { ids.get(at + 1) } else { at.checked_sub(1).and_then(|at| ids.get(at)) }),
        };
        if let Some(id) = target.cloned() {
            self.show_chat(id, window, cx);
        }
    }

    fn jump_to_chat(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.visible_chat_ids(cx).into_iter().nth(index) {
            self.show_chat(id, window, cx);
        }
    }

    fn show_chat(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.thread.as_deref() != Some(id.as_str()) {
            self.open_thread(Some(id), cx);
        }
        self.focus(window, cx);
    }

    /// T3's chat view: a printable key while the chat itself has focus
    /// (not its composer, find bar or list search) goes to the composer.
    fn type_into_composer(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        if !self.focus_handle.is_focused(window) || modifiers.platform || modifiers.control || modifiers.alt || modifiers.function {
            return;
        }
        let Some(text) = event.keystroke.key_char.clone().filter(|t| !t.is_empty() && !t.chars().any(char::is_control)) else { return };
        if self.subagent_of(cx) {
            return;
        }
        cx.stop_propagation();
        window.focus(&self.composer.focus_handle(cx), cx);
        self.composer.update(cx, |editor, cx| {
            let at = editor.text().len();
            editor.replace_range(at, at, &text, cx);
        });
    }

    /// ⌘V while the chat itself has focus pastes into the composer.
    fn paste_into_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.subagent_of(cx) {
            return;
        }
        window.focus(&self.composer.focus_handle(cx), cx);
        cx.defer_in(window, |_, window, cx| window.dispatch_action(Box::new(crate::editor::view::Paste), cx));
    }

    /// An agent's chat has no composer (its bar takes the place).
    pub(super) fn subagent_of(&self, cx: &App) -> bool {
        self.record(cx).is_some_and(|r| r.meta.subagent_of.is_some())
    }

    /// The pane root's listeners for the keys above.
    pub(super) fn key_listeners(&self, root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        let jump =
            |index: usize| move |this: &mut ChatPane, window: &mut Window, cx: &mut Context<ChatPane>| this.jump_to_chat(index, window, cx);
        let (j1, j2, j3, j4, j5, j6, j7, j8, j9) = (jump(0), jump(1), jump(2), jump(3), jump(4), jump(5), jump(6), jump(7), jump(8));
        root.on_action(cx.listener(|this, _: &NewChatKey, window, cx| this.new_chat(window, cx)))
            .on_action(cx.listener(|this, _: &PreviousChat, window, cx| this.step_chat(false, window, cx)))
            .on_action(cx.listener(|this, _: &NextChat, window, cx| this.step_chat(true, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleModelPicker, window, cx| this.toggle_picker(window, cx)))
            .on_action(cx.listener(|this, _: &OpenEffortMenu, window, cx| this.open_effort(window, cx)))
            .on_action(cx.listener(|this, _: &OpenPermissionsMenu, _, cx| this.open_menu(Menu::Permissions, cx)))
            .on_action(cx.listener(move |this, _: &JumpToChat1, window, cx| j1(this, window, cx)))
            .on_action(cx.listener(move |this, _: &JumpToChat2, window, cx| j2(this, window, cx)))
            .on_action(cx.listener(move |this, _: &JumpToChat3, window, cx| j3(this, window, cx)))
            .on_action(cx.listener(move |this, _: &JumpToChat4, window, cx| j4(this, window, cx)))
            .on_action(cx.listener(move |this, _: &JumpToChat5, window, cx| j5(this, window, cx)))
            .on_action(cx.listener(move |this, _: &JumpToChat6, window, cx| j6(this, window, cx)))
            .on_action(cx.listener(move |this, _: &JumpToChat7, window, cx| j7(this, window, cx)))
            .on_action(cx.listener(move |this, _: &JumpToChat8, window, cx| j8(this, window, cx)))
            .on_action(cx.listener(move |this, _: &JumpToChat9, window, cx| j9(this, window, cx)))
            .on_action(cx.listener(|this, _: &PasteIntoComposer, window, cx| this.paste_into_composer(window, cx)))
            .on_action(cx.listener(|this, _: &CopyChatLink, window, cx| {
                this.shown_chat_action(super::chat_actions::ChatAction::CopyLink, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &SettleChat, window, cx| this.shown_chat_action(super::chat_actions::ChatAction::Settle, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &PinChat, window, cx| this.shown_chat_action(super::chat_actions::ChatAction::Pin, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &RenameChat, window, cx| this.shown_chat_action(super::chat_actions::ChatAction::Rename, window, cx)),
            )
            .on_action(cx.listener(|this, _: &MarkChatUnread, window, cx| {
                this.shown_chat_action(super::chat_actions::ChatAction::MarkUnread, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleChatList, _, cx| this.toggle_chat_list(cx)))
            .on_action(cx.listener(|this, _: &StashPrompt, window, cx| this.stash_key(window, cx)))
            .on_action(cx.listener(|this, _: &UndoListAction, _, cx| this.undo_last(cx)))
            .on_action(cx.listener(|this, _: &PasteAsText, window, cx| {
                if !this.subagent_of(cx) {
                    window.focus(&this.composer.focus_handle(cx), cx);
                    this.paste_as_text(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &FocusChatList, window, cx| this.focus_chat_list(window, cx)))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                // The chat's menu (header or keyboard) has the keys while open.
                if this.chats.actions.is_some() && !this.chats.focus.is_focused(window) && this.chat_actions_key(event, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                // The prompt stash's menu (`stash`).
                let m = event.keystroke.modifiers;
                if !m.platform && !m.control && !m.alt && this.stash_menu_key(event.keystroke.key.as_str(), cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.controls_menu_key(event, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &crate::editor::view::LineUp, _, cx| {
                if this.controls_menu_step("up", cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &crate::editor::view::LineDown, _, cx| {
                if this.controls_menu_step("down", cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &crate::editor::view::Enter, _, cx| {
                if this.controls_menu_step("enter", cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &crate::editor::view::SimplifySelection, _, cx| {
                if this.controls_menu_step("escape", cx) {
                    cx.stop_propagation();
                }
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| this.type_into_composer(event, window, cx)))
            .on_modifiers_changed(cx.listener(|this, event: &ModifiersChangedEvent, _, cx| this.chat_modifiers(&event.modifiers, cx)))
    }

    /// T3's permissions chip (`bd84b1781`): on the composer only while the
    /// chat's permissions differ from Settings → Chat's for new chats; a
    /// click opens the choices.
    pub(super) fn permission_chip(&self, _pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let mode = self.shown_mode(self.settings(cx).mode, cx);
        if mode == self.shown_mode(super::super::model_picker::new_chat_mode(), cx) {
            return None;
        }
        let icon = match mode {
            RuntimeMode::ApprovalRequired => "lock",
            RuntimeMode::AutoAcceptEdits => "pen-line",
            RuntimeMode::Auto => "sparkles",
            RuntimeMode::FullAccess => "shield-off",
        };
        let tip = format!("Permissions: {}. {}.", mode.label(), mode.description());
        let open = self.menu == Some(Menu::Permissions);
        let placed = self.composing.placed.clone();
        // Under 400 px it moves behind the composer's ⋯ (`render_composer`).
        if self.tight_composer() {
            return None;
        }
        let control =
            ::ui::ComposerControl::new("chat-permissions").with_size(self.control_size()).icon(icon).open(open).label(mode.label());
        Some(
            div()
                .relative()
                .flex_none()
                .child(
                    canvas(
                        move |bounds, _, _| {
                            placed.borrow_mut().insert("permissions".into(), bounds);
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
                .child(control.tooltip_with(crate::keymap::tip(::ui::Tip::new(tip), "chat::OpenPermissionsMenu", cx)).on_click(
                    cx.listener(|this, event: &ClickEvent, _, cx| {
                        if ::ui::press::reopens_click("chat-menu", event) {
                            return;
                        }
                        this.open_menu(Menu::Permissions, cx)
                    }),
                ))
                .into_any_element(),
        )
    }

    /// The chat's permissions and the menu state (for the checks).
    pub fn menu_for_test(&self, cx: &App) -> Option<(String, Vec<String>, Option<usize>)> {
        let menu = self.menu?;
        let rows = self.menu_choices(menu, cx).into_iter().map(|c| format!("{}:{}", c.heading, c.label)).collect();
        Some((format!("{menu:?}"), rows, self.composing.menu_highlight))
    }

    pub fn permission_chip_for_test(&self, cx: &App) -> Option<RuntimeMode> {
        let mode = self.shown_mode(self.settings(cx).mode, cx);
        (mode != self.shown_mode(super::super::model_picker::new_chat_mode(), cx)).then_some(mode)
    }

    /// The model picker's effort row while keys are on its effort column.
    pub fn picker_effort_row_for_test(&self, cx: &App) -> Option<usize> {
        self.picker.read(cx).effort_row_for_test(cx)
    }

    pub fn picker_open_for_test(&self, cx: &App) -> bool {
        self.picker.read(cx).is_open()
    }
}
