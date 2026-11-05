//! What can be done to a chat, in one list shared by the list row's
//! right-click menu, the header's title menu and the keyboard's menu (T3
//! Code `67eebaca2`: `threadActionMenu.logic.ts`, the header title menu
//! `f9dd7216c`, `docs/user/keyboard-focus.md`'s ⇧F10): Rename, Regenerate
//! title, Copy link, Find in chat, Pin, Settle, auto-settle, Mark unread
//! and Delete.
//!
//! The keyboard's menu (⇧F10 or the menu key on a list row, Enter on the
//! header's title) is a popover of `ui::MenuRow`s: ↑↓ move, Enter runs,
//! Escape closes.

use super::*;
use chat_model::lifecycle::OrganizeAction;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatAction {
    Rename,
    RegenerateTitle,
    CopyLink,
    Find,
    Pin,
    Unpin,
    Settle,
    Unsettle,
    AutoSettleOff,
    AutoSettleOn,
    MarkUnread,
    Delete,
}

/// One row of a chat's menu.
#[derive(Clone, Debug)]
pub struct ActionRow {
    pub action: ChatAction,
    pub label: &'static str,
    pub icon: &'static str,
    /// The registry action whose key the row names.
    pub key: Option<&'static str>,
    pub disabled: bool,
    /// A separator goes before it.
    pub group: bool,
}

/// The keyboard's menu for a chat, where it opened, and its current row.
#[derive(Clone, Debug)]
pub(super) struct ActionsMenu {
    pub chat: String,
    pub at: Point<Pixels>,
    pub highlight: usize,
}

/// Where a rename's field shows: in the list's row, or in the header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RenameAt {
    List,
    Header,
}

impl ChatPane {
    /// Chat `id`'s menu rows, as its state stands: Find only for the chat shown.
    pub(super) fn chat_actions(&self, id: &str, cx: &App) -> Vec<ActionRow> {
        let summary = self.hub.read(cx).service.summaries().into_iter().find(|s| s.id == id);
        let pinned = summary.as_ref().is_some_and(|s| s.lifecycle.pinned_at.is_some());
        let settled = summary.as_ref().is_some_and(|s| chat_model::lifecycle::section_of(s, now_ms()) == chat_model::lifecycle::Section::Settled);
        let auto_off = summary.as_ref().is_some_and(|s| s.lifecycle.auto_settle == Some(false));
        let titling = self.hub.read(cx).service.engine().thread(id).is_some_and(|t| t.titling.is_some());
        let unread_ok = summary.as_ref().is_some_and(|s| s.completed_at.is_some()) && !self.chat_unread(id, cx);
        let row = |action, label, icon, key: Option<&'static str>| ActionRow { action, label, icon, key, disabled: false, group: false };
        let mut rows = vec![
            row(ChatAction::Rename, "Rename…", "pencil", Some("chat::RenameChat")),
            ActionRow { disabled: titling, ..row(ChatAction::RegenerateTitle, if titling { "Regenerating title…" } else { "Regenerate title" }, "sparkles", None) },
            row(ChatAction::CopyLink, "Copy link", "link", Some("chat::CopyChatLink")),
        ];
        if self.thread.as_deref() == Some(id) && self.record(cx).is_some_and(|r| !r.messages.is_empty()) {
            rows.push(row(ChatAction::Find, "Find in chat", "search", Some("chat::Find")));
        }
        rows.push(ActionRow { group: true, ..if pinned { row(ChatAction::Unpin, "Unpin", "pin-off", Some("chat::PinChat")) } else { row(ChatAction::Pin, "Pin", "pin", Some("chat::PinChat")) } });
        rows.push(if settled { row(ChatAction::Unsettle, "Un-settle", "undo-2", Some("chat::SettleChat")) } else { row(ChatAction::Settle, "Settle", "check", Some("chat::SettleChat")) });
        rows.push(if auto_off { row(ChatAction::AutoSettleOn, "Settle by itself when idle", "clock", None) } else { row(ChatAction::AutoSettleOff, "Never settle by itself", "clock", None) });
        if unread_ok {
            rows.push(row(ChatAction::MarkUnread, "Mark unread", "circle-dot", Some("chat::MarkChatUnread")));
        }
        rows.push(ActionRow { group: true, ..row(ChatAction::Delete, "Delete chat", "trash", None) });
        rows
    }

    /// Runs `action` on chat `id`.
    pub fn run_chat_action(&mut self, id: &str, action: ChatAction, window: &mut Window, cx: &mut Context<Self>) {
        self.chats.actions = None;
        let title = self.hub.read(cx).service.summaries().into_iter().find(|s| s.id == id).map(|s| s.title).or_else(|| self.record(cx).filter(|r| r.meta.id == id).map(|r| r.meta.title.clone())).unwrap_or_default();
        match action {
            ChatAction::Rename => {
                // In the list's row when the list shows it, else in the header.
                let at = if self.thread.as_deref() == Some(id) && !self.chat_list_shown() { RenameAt::Header } else { RenameAt::List };
                self.start_rename_at(id.to_owned(), title, at, window, cx);
            }
            ChatAction::RegenerateTitle => self.regenerate_title(id, cx),
            ChatAction::CopyLink => {
                crate::chat::links::copy_chat_link(id, &title, cx);
            }
            ChatAction::Find => self.open_find(window, cx),
            ChatAction::Pin => self.organize_chat(id, OrganizeAction::Pin, cx),
            ChatAction::Unpin => self.organize_chat(id, OrganizeAction::Unpin, cx),
            ChatAction::Settle => self.organize_chat(id, OrganizeAction::Settle, cx),
            ChatAction::Unsettle => self.organize_chat(id, OrganizeAction::Unsettle, cx),
            ChatAction::AutoSettleOff => self.organize_chat(id, OrganizeAction::AutoSettleOff, cx),
            ChatAction::AutoSettleOn => self.organize_chat(id, OrganizeAction::AutoSettleOn, cx),
            ChatAction::MarkUnread => self.mark_unread(id, cx),
            ChatAction::Delete => self.delete_chat(id.to_owned(), title, window, cx),
        }
        cx.notify();
    }

    /// The shown chat's action by key (⇧⌘C, ⇧⌘S, ⌥⌘P, F2, Mark unread).
    pub(super) fn shown_chat_action(&mut self, action: ChatAction, window: &mut Window, cx: &mut Context<Self>) {
        // The list's current row when the list has the keys.
        let target = self.list_cursor_focused(window).or_else(|| self.thread.clone().filter(|_| self.record(cx).is_some_and(|r| !r.messages.is_empty())));
        let Some(id) = target else { return };
        let action = match (action, self.chat_actions(&id, cx).iter().map(|r| r.action).collect::<Vec<_>>()) {
            (ChatAction::Pin, rows) if rows.contains(&ChatAction::Unpin) => ChatAction::Unpin,
            (ChatAction::Settle, rows) if rows.contains(&ChatAction::Unsettle) => ChatAction::Unsettle,
            (action, rows) if rows.contains(&action) => action,
            _ => return,
        };
        self.run_chat_action(&id, action, window, cx);
    }

    /// The keyboard's menu: its chat, current row and rows' labels (for the checks).
    pub fn chat_actions_for_test(&self, cx: &App) -> Option<(String, usize, Vec<String>)> {
        let menu = self.chats.actions.as_ref()?;
        Some((menu.chat.clone(), menu.highlight, self.chat_actions(&menu.chat, cx).into_iter().map(|r| r.label.to_owned()).collect()))
    }

    /// The header title's menu, as its click opens it (for the checks).
    pub fn open_title_menu_for_test(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.thread.clone() {
            let at = self.chats.title_bounds.get().bottom_left();
            self.open_chat_actions(id, at, cx);
        }
    }

    /// Opens the keyboard's menu for chat `id` at `at` (window coordinates).
    pub(super) fn open_chat_actions(&mut self, id: String, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.chats.actions = Some(ActionsMenu { chat: id, at, highlight: 0 });
        cx.notify();
    }

    /// ↑↓ Enter Escape while the keyboard's menu is open.
    pub(super) fn chat_actions_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.chats.actions.clone() else { return false };
        let rows = self.chat_actions(&menu.chat, cx);
        let count = rows.len();
        match event.keystroke.key.as_str() {
            "up" => self.chats.actions.as_mut().unwrap().highlight = (menu.highlight + count - 1) % count.max(1),
            "down" => self.chats.actions.as_mut().unwrap().highlight = (menu.highlight + 1) % count.max(1),
            "enter" => {
                if let Some(row) = rows.get(menu.highlight).filter(|r| !r.disabled) {
                    self.run_chat_action(&menu.chat, row.action, window, cx);
                }
            }
            "escape" => self.chats.actions = None,
            _ => return true,
        }
        cx.notify();
        true
    }

    /// The keyboard's menu, drawn over everything.
    pub(super) fn render_chat_actions(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.chats.actions.clone()?;
        let mut panel = ::ui::Panel::popover().min_w(px(220.)).p(px(4.));
        for (index, row) in self.chat_actions(&menu.chat, cx).into_iter().enumerate() {
            if row.group && index > 0 {
                panel = panel.child(::ui::menu_separator(cx));
            }
            let chat = menu.chat.clone();
            let action = row.action;
            let hint = row.key.and_then(|key| crate::keymap::hint(key, cx));
            let mut item = ::ui::MenuRow::new(SharedString::from(format!("chat-action-{index}")), row.label)
                .icon(row.icon)
                .active(index == menu.highlight)
                .disabled(row.disabled)
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.run_chat_action(&chat, action, window, cx)));
            if let Some(hint) = hint {
                item = item.hint(div().child(hint));
            }
            if action == ChatAction::Delete {
                item = item.danger();
            }
            panel = panel.child(item);
        }
        let pane = cx.entity().downgrade();
        Some(
            ::ui::popover_at("chat-actions", menu.at, panel, move |_, cx| {
                let _ = pane.update(cx, |this, cx| {
                    this.chats.actions = None;
                    cx.notify();
                });
            })
            .into_any_element(),
        )
    }

    /// The header's title: a button that opens the chat's menu (T3's
    /// header title menu), or the rename field while renaming there.
    pub(super) fn render_title(&self, title: SharedString, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        if let Some(input) = self.header_rename() {
            return div().flex_1().min_w_0().pl(px(4.)).child(::ui::TextField::input(&input).xsmall().w_full()).into_any_element();
        }
        let Some(id) = self.thread.clone().filter(|_| self.record(cx).is_some_and(|r| !r.messages.is_empty())) else {
            return div().flex_1().min_w_0().pl(px(4.)).text_style(::ui::Type::Large).font_weight(::ui::tokens::CONTROL_WEIGHT).text_color(pal.document_foreground).whitespace_nowrap().overflow_hidden().text_ellipsis().child(title).into_any_element();
        };
        let bounds = self.chats.title_bounds.clone();
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .child(
                div()
                    .relative()
                    .min_w_0()
                    .child(::ui::measure(bounds.clone()))
                    .child(
                        // T3's header title (`ChatHeader`, 67eebaca2): 14 px medium,
                        // a 14 px chevron that shows while it is hovered.
                        ::ui::Button::new("chat-title")
                            .label(title)
                            .child(::ui::Reveal::reveal_on_hover(div().flex().flex_none().child(::ui::Icon::new("chevron-down").size(::ui::IconSize::Sm).color(pal.muted_foreground)), "ui-button"))
                            .ghost()
                            .small()
                            .h(px(28.))
                            .px(px(6.))
                            .text_size(::ui::Type::Large.size())
                            .line_height(::ui::Type::Large.line_height())
                            .text_color(pal.document_foreground)
                            .tooltip("Chat actions")
                            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                                // The press that just closed the menu doesn't open it again.
                                if ::ui::press::reopens_click("chat-actions", event) {
                                    return;
                                }
                                let at = bounds.get().bottom_left();
                                this.open_chat_actions(id.clone(), at, cx);
                            })),
                    ),
            )
            .into_any_element()
    }
}
