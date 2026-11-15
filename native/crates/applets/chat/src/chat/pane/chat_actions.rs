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
//!
//! Snooze… (T3's Snooze, `docs/user/thread-sidebar.md` "Snooze until
//! later") opens the same popover on its choices (`lifecycle::snooze_presets`)
//! and a field for Custom… (`lifecycle::parse_snooze`: `90m`, `3h`, `2d`,
//! `tomorrow 9:00`, `2026-11-06 14:30`); a snoozed chat waits on the
//! Settled shelf ("until 9:00") and comes back on top, or early when it
//! needs you or you send to it; Wake now brings it back.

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
    Snooze,
    Wake,
    Delete,
}

/// When a snooze ends, as its row says it: a time today, else a day and time.
pub fn wake_label(at: Millis) -> String {
    use chrono::{Local, TimeZone};
    let Some(when) = Local.timestamp_millis_opt(at).single() else { return String::new() };
    if when.date_naive() == Local::now().date_naive() { when.format("%H:%M").to_string() } else { when.format("%a %H:%M").to_string() }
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
    /// Showing Snooze's choices, with Custom…'s field.
    pub snooze: Option<Entity<::ui::TextInput>>,
    /// Custom… couldn't be read.
    pub snooze_error: bool,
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
        let settled =
            summary.as_ref().is_some_and(|s| chat_model::lifecycle::section_of(s, now_ms()) == chat_model::lifecycle::Section::Settled);
        let auto_off = summary.as_ref().is_some_and(|s| s.lifecycle.auto_settle == Some(false));
        let titling = self.hub.read(cx).service.engine().thread(id).is_some_and(|t| t.titling.is_some());
        let unread_ok = summary.as_ref().is_some_and(|s| s.completed_at.is_some()) && !self.chat_unread(id, cx);
        let row = |action, label, icon, key: Option<&'static str>| ActionRow { action, label, icon, key, disabled: false, group: false };
        let mut rows = vec![
            row(ChatAction::Rename, "Rename…", "pencil", Some("chat::RenameChat")),
            ActionRow {
                disabled: titling,
                ..row(ChatAction::RegenerateTitle, if titling { "Regenerating title…" } else { "Regenerate title" }, "sparkles", None)
            },
            row(ChatAction::CopyLink, "Copy link", "link", Some("chat::CopyChatLink")),
        ];
        if self.thread.as_deref() == Some(id) && self.record(cx).is_some_and(|r| !r.messages.is_empty()) {
            rows.push(row(ChatAction::Find, "Find in chat", "search", Some("chat::Find")));
        }
        rows.push(ActionRow {
            group: true,
            ..if pinned {
                row(ChatAction::Unpin, "Unpin", "pin-off", Some("chat::PinChat"))
            } else {
                row(ChatAction::Pin, "Pin", "pin", Some("chat::PinChat"))
            }
        });
        rows.push(if settled {
            row(ChatAction::Unsettle, "Un-settle", "undo-2", Some("chat::SettleChat"))
        } else {
            row(ChatAction::Settle, "Settle", "check", Some("chat::SettleChat"))
        });
        rows.push(if auto_off {
            row(ChatAction::AutoSettleOn, "Settle by itself when idle", "clock", None)
        } else {
            row(ChatAction::AutoSettleOff, "Never settle by itself", "clock", None)
        });
        if unread_ok {
            rows.push(row(ChatAction::MarkUnread, "Mark unread", "circle-dot", Some("chat::MarkChatUnread")));
        }
        let snoozed = summary.as_ref().is_some_and(|s| s.lifecycle.snoozed_until.is_some_and(|u| u > now_ms()));
        rows.push(if snoozed {
            row(ChatAction::Wake, "Wake now", "alarm-clock-off", None)
        } else {
            row(ChatAction::Snooze, "Snooze…", "alarm-clock", None)
        });
        rows.push(ActionRow { group: true, ..row(ChatAction::Delete, "Delete chat", "trash", None) });
        rows
    }

    /// Runs `action` on chat `id`.
    pub fn run_chat_action(&mut self, id: &str, action: ChatAction, window: &mut Window, cx: &mut Context<Self>) {
        self.chats.last_menu_at = self.chats.actions.take().map(|m| m.at);
        let title = self
            .hub
            .read(cx)
            .service
            .summaries()
            .into_iter()
            .find(|s| s.id == id)
            .map(|s| s.title)
            .or_else(|| self.record(cx).filter(|r| r.meta.id == id).map(|r| r.meta.title.clone()))
            .unwrap_or_default();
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
            ChatAction::Snooze => self.open_snooze(id.to_owned(), window, cx),
            ChatAction::Wake => self.organize_chat(id, OrganizeAction::Unsettle, cx),
            ChatAction::Delete => self.delete_chat(id.to_owned(), title, window, cx),
        }
        cx.notify();
    }

    /// The shown chat's action by key (⇧⌘C, ⇧⌘S, ⌥⌘P, F2, Mark unread).
    pub(super) fn shown_chat_action(&mut self, action: ChatAction, window: &mut Window, cx: &mut Context<Self>) {
        // The list's current row when the list has the keys.
        let target = self
            .list_cursor_focused(window)
            .or_else(|| self.thread.clone().filter(|_| self.record(cx).is_some_and(|r| !r.messages.is_empty())));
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
        self.chats.actions = Some(ActionsMenu { chat: id, at, highlight: 0, snooze: None, snooze_error: false });
        cx.notify();
    }

    /// Snooze…: the menu shows the choices, where the chat's menu was (or
    /// below its row, or the header's title).
    pub(super) fn open_snooze(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let at = self
            .chats
            .last_menu_at
            .take()
            .or_else(|| self.chats_row_bounds(&id).map(|b| b.bottom_left() + point(px(12.), px(-8.))))
            .unwrap_or_else(|| self.chats.title_bounds.get().bottom_left());
        let pane = cx.entity().downgrade();
        let chat = id.clone();
        let input = cx.new(|cx| ::ui::TextInput::sized("Custom: 90m, 3h, 2d, tomorrow 9:00", "", 13., window, cx, |_, _, _| {}));
        let field = input.clone();
        input.update(cx, |input, _| {
            input.on_key(move |key, _, cx| match key {
                ::ui::InputKey::Enter { .. } => {
                    let text = field.read(cx).text(cx);
                    let chat = chat.clone();
                    let _ = pane.update(cx, |this, cx| this.snooze_custom(&chat, &text, cx));
                    true
                }
                ::ui::InputKey::Escape => {
                    let _ = pane.update(cx, |this, cx| {
                        this.chats.actions = None;
                        cx.notify();
                    });
                    true
                }
                _ => false,
            });
        });
        self.chats.actions = Some(ActionsMenu { chat: id, at, highlight: 0, snooze: Some(input), snooze_error: false });
        cx.notify();
    }

    /// Snoozes chat `id` until `until`.
    pub fn snooze_chat(&mut self, id: &str, until: Millis, cx: &mut Context<Self>) {
        self.chats.actions = None;
        self.organize_chat(id, OrganizeAction::Snooze(until), cx);
        cx.notify();
    }

    /// Custom…'s field: a duration or a time, else it says it can't read it.
    pub fn snooze_custom(&mut self, id: &str, text: &str, cx: &mut Context<Self>) {
        match chat_model::lifecycle::parse_snooze(text, now_ms()) {
            Some(until) => self.snooze_chat(id, until, cx),
            None => {
                if let Some(menu) = self.chats.actions.as_mut() {
                    menu.snooze_error = true;
                }
                cx.notify();
            }
        }
    }

    /// ↑↓ Enter Escape while the keyboard's menu is open.
    pub(super) fn chat_actions_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.chats.actions.clone() else { return false };
        if menu.snooze.is_some() {
            let presets = chat_model::lifecycle::snooze_presets(now_ms());
            let count = presets.len();
            match event.keystroke.key.as_str() {
                "up" => self.chats.actions.as_mut().unwrap().highlight = (menu.highlight + count - 1) % count.max(1),
                "down" => self.chats.actions.as_mut().unwrap().highlight = (menu.highlight + 1) % count.max(1),
                "enter" => {
                    // Custom…'s text when there is some, else the current choice.
                    let typed = menu.snooze.as_ref().map(|i| i.read(cx).text(cx)).unwrap_or_default();
                    if !typed.trim().is_empty() {
                        self.snooze_custom(&menu.chat, &typed, cx);
                    } else if let Some((_, until)) = presets.get(menu.highlight) {
                        self.snooze_chat(&menu.chat, *until, cx);
                    }
                }
                "escape" => self.chats.actions = None,
                _ => return false,
            }
            cx.notify();
            return true;
        }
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
        if let Some(input) = menu.snooze.clone() {
            panel = panel.child(::ui::menu_label("Snooze until", cx));
            for (index, (label, until)) in chat_model::lifecycle::snooze_presets(now_ms()).into_iter().enumerate() {
                let chat = menu.chat.clone();
                panel = panel.child(
                    ::ui::MenuRow::new(SharedString::from(format!("chat-snooze-{index}")), label)
                        .icon("alarm-clock")
                        .hint(div().child(wake_label(until)))
                        .active(index == menu.highlight)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.snooze_chat(&chat, until, cx))),
                );
            }
            panel = panel
                .child(::ui::menu_separator(cx))
                .child(::ui::menu_label("Custom…", cx))
                .child(div().px(px(6.)).pb(px(4.)).child(::ui::TextField::input(&input).xsmall().w_full()));
            if menu.snooze_error {
                panel = panel.child(
                    div()
                        .px(px(8.))
                        .pb(px(4.))
                        .text_style(::ui::Type::Caption)
                        .text_color(::ui::colors(cx).danger)
                        .child("Write a duration (90m, 3h, 2d) or a later time (tomorrow 9:00, 2026-11-06 14:30)."),
                );
            }
            let pane = cx.entity().downgrade();
            return Some(
                // press-outside: a row of the chat menu opens it; the menu is gone by then.
                ::ui::popover_at("chat-snooze", menu.at, panel, move |_, cx| {
                    let _ = pane.update(cx, |this, cx| {
                        this.chats.actions = None;
                        cx.notify();
                    });
                })
                .into_any_element(),
            );
        }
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
            return div()
                .flex_1()
                .min_w_0()
                .pl(px(4.))
                .text_style(::ui::Type::Large)
                .font_weight(::ui::tokens::CONTROL_WEIGHT)
                .text_color(pal.document_foreground)
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(title)
                .into_any_element();
        };
        let bounds = self.chats.title_bounds.clone();
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .child(
                div().relative().min_w_0().child(::ui::measure(bounds.clone())).child(
                    // T3's header title (`ChatHeader`, 67eebaca2): 14 px medium,
                    // a 14 px chevron that shows while it is hovered.
                    ::ui::Button::new("chat-title")
                        .label(title)
                        .child(::ui::Reveal::reveal_on_hover(
                            div()
                                .flex()
                                .flex_none()
                                .child(::ui::Icon::new("chevron-down").size(::ui::IconSize::Sm).color(pal.muted_foreground)),
                            "ui-button",
                        ))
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
