//! Selecting and copying in messages (docs/native-chat.md, D8): a drag,
//! double click (a word) or triple click (a line) selects within one
//! message, as a range of its Markdown source; ⌘C copies that Markdown. Each
//! finished message has Electron's meta row under it on hover: its time and
//! a copy button (`Timeline.tsx`'s `CopyButton`), which shows a check for
//! 1.5 s.

use super::*;
use std::ops::Range;
use std::time::Instant;

actions!(chat_pane, [CopySelection]);

pub fn init(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("cmd-c", CopySelection, Some("ChatPane"))]);
}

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
}

/// `time.format`: 3:04 PM.
fn clock(at: Millis) -> String {
    use chrono::TimeZone as _;
    chrono::Local.timestamp_millis_opt(at).single().map(|d| d.format("%-I:%M %p").to_string()).unwrap_or_default()
}

/// `fullTime`: Mon, Oct 19, 2026, 3:04 PM.
fn full_clock(at: Millis) -> String {
    use chrono::TimeZone as _;
    chrono::Local.timestamp_millis_opt(at).single().map(|d| d.format("%a, %b %-d, %Y, %-I:%M %p").to_string()).unwrap_or_default()
}

impl ChatPane {
    /// The rows a message is drawn in.
    fn message_rows(&self, message: &str) -> Range<usize> {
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

    fn clear_selection(&mut self) {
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
        let link = (event.click_count == 1 && !event.modifiers.shift && !event.modifiers.alt).then(|| doc.borrow().link_at(event.position)).flatten();
        if let Some(target) = link {
            self.clear_selection();
            let options = crate::workspace::LinkOptions { keep: true, ..crate::workspace::LinkOptions::from_modifiers(event.modifiers) };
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

    /// A drawn message's parsed Markdown (for the checks).
    pub fn message_doc(&self, message: &str) -> Option<Rc<RefCell<MessageDoc>>> {
        self.docs.get(message).cloned()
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

    /// A message's Markdown, selectable: presses there select in it.
    pub(super) fn selectable(&self, message: &str, body: impl IntoElement, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = message.to_owned();
        div()
            .id(SharedString::from(format!("chat-text-{message}")))
            .cursor(CursorStyle::IBeam)
            .child(body)
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, window, cx| this.select_down(&id, event, window, cx)))
    }

    /// `.chat-meta`: the time and the copy button, shown while the row is
    /// hovered. `group` names the row.
    pub(super) fn meta_row(&self, message: &ChatMessage, group: SharedString, pal: Pal, cx: &mut Context<Self>) -> Div {
        let copied = self.selecting.copied.as_ref().is_some_and(|(id, _)| *id == message.id);
        let copy = {
            let message = message.clone();
            div()
                .id(SharedString::from(format!("chat-copy-{}", message.id)))
                .flex()
                .items_center()
                .px(px(5.))
                .py(px(3.))
                .rounded(px(5.))
                .cursor_pointer()
                .hover(move |s| s.bg(pal.hover))
                .child(icons::icon(if copied { "check" } else { "copy" }, 13., pal.muted))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.copy_message(&message, cx)))
        };
        div()
            .flex()
            .items_center()
            .gap(px(2.))
            .min_h(px(22.))
            .text_size(px(11.))
            .text_color(pal.muted)
            .font_family(UI_FONT)
            .opacity(if copied { 1. } else { 0. })
            .group_hover(group, |s| s.opacity(1.))
            .child(div().id(SharedString::from(format!("chat-time-{}", message.id))).px(px(4.)).child(clock(message.created_at)).tooltip({
                let full = full_clock(message.created_at);
                move |window, cx| Tooltip::new(full.clone()).build(window, cx)
            }))
            .child(copy)
            .children(self.message_actions(message, pal, cx))
    }
}
