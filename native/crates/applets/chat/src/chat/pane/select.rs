//! Selecting and copying in messages (docs/native-chat.md, D8): a drag,
//! double click (a word) or triple click (a line) selects within one
//! message, as a range of its Markdown source; ⌘C copies that Markdown. Each
//! finished message has Electron's meta row under it on hover: its time and
//! a copy button (`Timeline.tsx`'s `CopyButton`), which shows a check for
//! 1.5 s. A selection in a reply offers Quote at its end (T3 Code's
//! `AssistantSelectionToolbar`): the passage goes to the composer as a
//! Markdown quote.

use super::*;
use std::ops::Range;
use std::time::Instant;

actions!(chat_pane, [CopySelection]);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Unit {
    #[default]
    Character,
    Word,
    Line,
}

/// The pane's selection state; the range itself lives in the message's
/// [`MessageDoc`].
#[derive(Default)]
pub(super) struct Selecting {
    /// The message holding the selection.
    message: Option<String>,
    dragging: bool,
    unit: Unit,
    /// The word or line the press selected, kept whole while dragging.
    pressed: Range<u32>,
    /// A message whose copy button copied it, until when.
    copied: Option<(String, Instant)>,
    /// The file link the last right-click in a message was on (its menu's
    /// Reveal in Files and Reveal in Finder, as a note's link offers).
    menu_link: Option<String>,
}

/// Longer selections can't be quoted (T3 limits its citations too).
const QUOTE_LIMIT: usize = 4000;

/// `> ` before every line, then a blank line for the reply.
pub fn quoted(text: &str) -> String {
    let lines: Vec<String> =
        text.trim_end().lines().map(|line| if line.trim().is_empty() { ">".to_owned() } else { format!("> {line}") }).collect();
    format!("{}\n\n", lines.join("\n"))
}

/// Whether times are written with 24 hours: Settings → Chat, "Time format"
/// (`chatTimestampFormat`, T3's `timestampFormat`), System following macOS.
pub(crate) fn hours24(cx: &App) -> bool {
    use note_model::settings::TimestampFormat;
    match crate::appearance::settings(cx).chat_timestamps {
        TimestampFormat::Hours24 => true,
        TimestampFormat::Hours12 => false,
        TimestampFormat::Locale => app_core::clock_format::system_24_hour(),
    }
}

/// `time.format`: 3:04 PM, or 15:04.
pub(crate) fn clock(at: Millis, hours24: bool) -> String {
    use chrono::TimeZone as _;
    chrono::Local
        .timestamp_millis_opt(at)
        .single()
        .map(|d| d.format(if hours24 { "%H:%M" } else { "%-I:%M %p" }).to_string())
        .unwrap_or_default()
}

/// `fullTime`: Mon, Oct 19, 2026, 3:04 PM (or 15:04).
fn full_clock(at: Millis, hours24: bool) -> String {
    use chrono::TimeZone as _;
    chrono::Local
        .timestamp_millis_opt(at)
        .single()
        .map(|d| d.format(if hours24 { "%a, %b %-d, %Y, %H:%M" } else { "%a, %b %-d, %Y, %-I:%M %p" }).to_string())
        .unwrap_or_default()
}

impl ChatPane {
    /// A drawn message's code blocks' wrap, in order (for the checks).
    pub fn code_wraps_for_test(&self, id: &str) -> Vec<bool> {
        self.docs.get(id).map(|d| d.borrow().code_wraps()).unwrap_or_default()
    }

    /// A message's time as its row writes it (for the checks).
    pub fn message_time_for_test(&self, id: &str, cx: &App) -> Option<String> {
        self.record(cx)?.messages.iter().find(|m| m.id == id).map(|m| clock(m.created_at, hours24(cx)))
    }

    /// The rows a message is drawn in.
    pub(super) fn message_rows(&self, message: &str) -> Range<usize> {
        let is = |row: &Row| matches!(row, Row::User(id) | Row::Assistant(id, _) if id == message);
        match self.rows.iter().position(is) {
            Some(first) => first..first + self.rows[first..].iter().take_while(|r| is(r)).count(),
            None => 0..0,
        }
    }

    /// Draws a message's rows again (its selection or meta row changed).
    fn repaint_message(&self, message: &str) {
        let rows = self.message_rows(message);
        if !rows.is_empty() {
            self.list.remeasure_items(rows);
        }
    }

    pub(super) fn clear_selection(&mut self) {
        if let Some(message) = self.selecting.message.take() {
            if let Some(doc) = self.docs.get(&message) {
                doc.borrow_mut().set_selection(None);
            }
            self.repaint_message(&message);
        }
        self.selecting.dragging = false;
    }

    /// A press in a message starts a selection there.
    pub(super) fn select_down(&mut self, message: &str, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(message).cloned() else { return };
        cx.stop_propagation();
        // A link opens (⌥-click selects in it instead, as in a note). The
        // borrow ends before the selection clears: holding it there panicked
        // when this message held a selection.
        let plain = event.click_count == 1 && !event.modifiers.shift && !event.modifiers.alt;
        let link = plain.then(|| doc.borrow().link_at(event.position)).flatten();
        // A chat chip or a citation opens its chat (`cite`).
        let link = link.or_else(|| plain.then(|| self.chip_link_at(message, event.position, cx)).flatten());
        if let Some(target) = link {
            self.clear_selection();
            let options = crate::host::LinkOptions { keep: true, ..crate::host::LinkOptions::from_modifiers(event.modifiers) };
            cx.emit(ChatEvent::OpenLink { target, options });
            return;
        }
        let offset = doc.borrow().offset_at(event.position);
        let same = self.selecting.message.as_deref() == Some(message);
        if !same {
            self.clear_selection();
        }
        let (unit, range) = match event.click_count {
            0 | 1 => (Unit::Character, offset..offset),
            2 => (Unit::Word, doc.borrow().word_at(offset)),
            _ => (Unit::Line, doc.borrow().line_at(offset)),
        };
        let selection = match doc.borrow().selection() {
            Some((anchor, _)) if same && event.modifiers.shift && unit == Unit::Character => (anchor, offset),
            _ => (range.start, range.end),
        };
        doc.borrow_mut().set_selection(Some(selection));
        self.selecting.message = Some(message.to_owned());
        self.selecting.dragging = true;
        self.selecting.unit = unit;
        self.selecting.pressed = range;
        window.focus(&self.focus_handle, cx);
        self.repaint_message(message);
        cx.notify();
    }

    pub(super) fn select_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.selecting.dragging || event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let Some(message) = self.selecting.message.clone() else { return };
        let Some(doc) = self.docs.get(&message).cloned() else { return };
        let offset = doc.borrow().offset_at(event.position);
        let pressed = self.selecting.pressed.clone();
        let extent = match self.selecting.unit {
            Unit::Character => offset..offset,
            Unit::Word => doc.borrow().word_at(offset),
            Unit::Line => doc.borrow().line_at(offset),
        };
        let selection = if self.selecting.unit == Unit::Character {
            let anchor = doc.borrow().selection().map(|s| s.0).unwrap_or(offset);
            (anchor, offset)
        } else if extent.start < pressed.start {
            (pressed.end, extent.start)
        } else {
            (pressed.start, extent.end.max(pressed.end))
        };
        if doc.borrow().selection() != Some(selection) {
            doc.borrow_mut().set_selection(Some(selection));
            self.repaint_message(&message);
            cx.notify();
        }
    }

    pub(super) fn select_up(&mut self, _: &MouseUpEvent, _: &mut Context<Self>) {
        self.selecting.dragging = false;
    }

    /// A press elsewhere in the pane clears the selection.
    pub(super) fn press_elsewhere(&mut self, cx: &mut Context<Self>) {
        if self.selecting.message.is_some() {
            self.clear_selection();
            cx.notify();
        }
    }

    /// ⌘C: the selected Markdown.
    pub(super) fn copy_selection(&mut self, _: &CopySelection, _: &mut Window, cx: &mut Context<Self>) {
        let text = self.selected_text();
        match text {
            Some(text) => crate::app_clipboard::write_text(text, cx),
            None => cx.propagate(),
        }
    }

    /// The selection's message and Markdown (also for the checks).
    pub fn selection(&self) -> Option<(String, String)> {
        let message = self.selecting.message.clone()?;
        let text = self.docs.get(&message)?.borrow().selected_text()?.to_owned();
        Some((message, text))
    }

    /// Cite (once Quote): the selection becomes a citation chip in the
    /// composer (`cite`); without a chat to cite from, a Markdown quote.
    pub fn quote_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.selected_text().filter(|t| !t.trim().is_empty() && t.len() <= QUOTE_LIMIT) else { return };
        if self.cite_selection(window, cx) {
            return;
        }
        let current = self.composer.read(cx).text().to_owned();
        let next = if current.trim().is_empty() { quoted(&text) } else { format!("{}\n\n{}", current.trim_end(), quoted(&text)) };
        self.composer.update(cx, |editor, cx| editor.set_text(next, cx));
        self.clear_selection();
        window.focus(&self.composer.focus_handle(cx), cx);
        cx.notify();
    }

    /// Quote, at the end of a finished selection in a reply.
    pub(super) fn render_quote_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.selecting.dragging {
            return None;
        }
        let message = self.selecting.message.clone()?;
        let is_reply = self.record(cx).is_some_and(|r| r.messages.iter().any(|m| m.id == message && m.role == Role::Assistant));
        let doc = self.docs.get(&message)?.borrow();
        let range = doc.selected_range().filter(|r| !r.is_empty() && is_reply)?;
        let too_long = range.len() > QUOTE_LIMIT;
        let end = doc.point_for(range.end)?;
        drop(doc);
        let pane = self.bounds.get();
        if !pane.contains(&end) {
            return None;
        }
        let pal = *::ui::colors(cx);
        let width = if too_long { 150. } else { 84. };
        let left = (end.x - pane.left()).min(pane.size.width - px(width + 8.)).max(px(8.));
        let top = (end.y - pane.top() + px(14.)).min(pane.size.height - px(40.));
        Some(
            div()
                .absolute()
                .left(left)
                .top(top)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    ::ui::floating_surface(&pal)
                        .rounded_full()
                        .p(px(1.))
                        .child(
                            ::ui::Button::new("chat-quote-selection")
                                .icon("quote")
                                .label(if too_long { "Shorten selection" } else { "Cite" })
                                .ghost()
                                .xsmall()
                                .rounded_full()
                                .disabled(too_long)
                                .tooltip("Cite it in your message: a chip that links back to this passage")
                                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.quote_selection(window, cx))),
                        )
                        .child(super::probe::probe("chat-cite")),
                )
                .into_any_element(),
        )
    }

    /// A drawn message's parsed Markdown (for the checks).
    pub fn message_doc(&self, message: &str) -> Option<Rc<RefCell<MessageDoc>>> {
        self.docs.get(message).cloned()
    }

    pub fn quote_button_shown(&self, cx: &mut Context<Self>) -> bool {
        self.render_quote_button(cx).is_some()
    }

    pub(super) fn has_selection(&self) -> bool {
        self.selecting.message.is_some()
    }

    fn selected_text(&self) -> Option<String> {
        self.selection().map(|(_, text)| text)
    }

    /// Copies a whole message, as its copy button does.
    pub fn copy_message(&mut self, message: &ChatMessage, cx: &mut Context<Self>) {
        crate::app_clipboard::write_text(message.text.clone(), cx);
        self.selecting.copied = Some((message.id.clone(), Instant::now()));
        self.repaint_message(&message.id);
        let id = message.id.clone();
        cx.spawn(async move |this: WeakEntity<ChatPane>, cx: &mut AsyncApp| {
            cx.background_executor().timer(Duration::from_millis(1500)).await;
            let _ = this.update(cx, |this, cx| {
                if this.selecting.copied.as_ref().is_some_and(|(copied, at)| *copied == id && at.elapsed() >= Duration::from_millis(1400)) {
                    this.selecting.copied = None;
                    this.repaint_message(&id);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// A message's Markdown, selectable: presses there select in it. Its
    /// right-click menu reveals a file link's file (`file_actions`) and copies.
    pub(super) fn selectable(&self, message: &str, body: impl IntoElement, cx: &mut Context<Self>) -> AnyElement {
        use ::ui::menu::ContextMenuExt as _;
        let (id, menu_id) = (message.to_owned(), message.to_owned());
        let pane = cx.entity().downgrade();
        div()
            .id(SharedString::from(format!("chat-text-{message}")))
            .cursor(CursorStyle::IBeam)
            .child(body)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| this.select_down(&id, event, window, cx)),
            )
            // Before the menu builds (in the bubble phase, a frame later).
            .capture_any_mouse_down(cx.listener(move |this, event: &MouseDownEvent, _, _| {
                if event.button == MouseButton::Right {
                    let link = this.docs.get(&menu_id).and_then(|doc| doc.borrow().link_at(event.position));
                    this.selecting.menu_link = link;
                }
            }))
            .context_menu(move |menu, _, cx| {
                let Some(this) = pane.upgrade() else { return menu };
                let (link, selected) = {
                    let this = this.read(cx);
                    (this.selecting.menu_link.clone(), this.selection().is_some())
                };
                let mut menu = menu;
                if let Some(link) = link {
                    let pane = this.downgrade();
                    let target = link.clone();
                    menu = crate::file_actions::link_rows(menu, &link, move |action, _, cx| {
                        let _ = pane.update(cx, |_, cx| cx.emit(ChatEvent::LinkAction { target: target.clone(), action }));
                    })
                    .separator();
                }
                let pane = this.downgrade();
                menu.item(::ui::menu::PopupMenuItem::new("Copy").icon(::ui::menu::icon("copy")).disabled(!selected).on_click(
                    move |_, window, cx| {
                        let _ = pane.update(cx, |this, cx| this.copy_selection(&CopySelection, window, cx));
                    },
                ))
            })
            .into_any_element()
    }

    /// `.chat-meta`: the time and the copy button, shown while the row is
    /// hovered. `group` names the row.
    pub(super) fn meta_row(&self, message: &ChatMessage, group: SharedString, pal: ::ui::Colors, cx: &mut Context<Self>) -> Div {
        let copied = self.selecting.copied.as_ref().is_some_and(|(id, _)| *id == message.id);
        let copy = {
            let message = message.clone();
            ::ui::Button::new(SharedString::from(format!("chat-copy-{}", message.id)))
                .icon(if copied { "check" } else { "copy" })
                .quiet()
                .xsmall()
                .tooltip(if copied { "Copied" } else { "Copy" })
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.copy_message(&message, cx)))
        };
        // T3's action row: 12 px, the time first, actions shown while the
        // row is hovered (`ui::Reveal`), or while a copy's check shows.
        let row = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .min_h(px(22.))
            .text_style(::ui::Type::Small)
            .text_color(pal.document_muted)
            .font_family(::ui::FONT);
        let row = if copied { row } else { ::ui::Reveal::reveal_on_hover(row, group) };
        row.child(
            div()
                .id(SharedString::from(format!("chat-time-{}", message.id)))
                .px(px(4.))
                .tabular_nums()
                .child(clock(message.created_at, hours24(cx)))
                .tooltip({
                    let full = full_clock(message.created_at, hours24(cx));
                    move |window, cx| ::ui::Tip::new(full.clone()).build(window, cx)
                }),
        )
        .child(copy)
        .children(self.message_actions(message, pal, cx))
    }
}
