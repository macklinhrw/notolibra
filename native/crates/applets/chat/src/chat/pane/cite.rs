//! Cite (T3 Code's `AssistantSelectionToolbar`, `AssistantCitationChip`,
//! `AssistantCitationCommentEditor` and `assistantCitationCommentDismissal`,
//! read at upstream `15271c8d0`; behaviour and look only): a selection in a
//! reply becomes a citation chip in the composer (the quoted text, 32
//! characters either side of it, the chat and message it's from, a
//! back-link to the passage), and a comment popover opens under the cited
//! text: Enter saves, ⇧Enter starts a line, ⌘Enter saves and sends, Esc or
//! Cancel leaves the chip as it was, and a press outside saves a changed
//! draft. The chip shows a quote mark and its label (the comment, else the
//! quote; T3's `assistantCitationLabel`) and a pencil that opens the popover
//! again, under the passage when it's on screen, else over the chip.

use super::*;
use crate::chat::links::{self, Quote};
use std::ops::Range;

/// T3's limits on a comment and on the context kept either side of a quote.
const COMMENT_LIMIT: usize = 8_000;
const CONTEXT: usize = 32;
/// T3's popover width (`width="md"`).
const POPOVER_WIDTH: f32 = 320.;

pub(super) struct Editing {
    citation: ContextRecord,
    field: Entity<::ui::TextareaState>,
    /// The cited passage, to hang the popover under: its message and range.
    source: Option<(String, Range<u32>)>,
    _subscription: Subscription,
}

#[derive(Default)]
pub(super) struct Citing {
    /// The citation whose comment is being written, and its field.
    editing: Option<Editing>,
}

/// Up to `CONTEXT` characters of a passage's Markdown as read: marks
/// dropped, spaces collapsed; `before` keeps the end, else the start.
fn context(markdown: &str, before: bool) -> String {
    let plain: String = markdown.chars().filter(|c| !matches!(c, '*' | '_' | '`' | '#' | '>' | '~')).collect();
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let spaced = |edge: bool| if edge { " " } else { "" };
    let chars: Vec<char> = plain.chars().collect();
    let kept: String = if before {
        chars[chars.len().saturating_sub(CONTEXT)..].iter().collect()
    } else {
        chars[..chars.len().min(CONTEXT)].iter().collect()
    };
    // A space at the passage's edge is kept, so the quote reads as words.
    let edge = if before { markdown.ends_with(char::is_whitespace) } else { markdown.starts_with(char::is_whitespace) };
    if kept.is_empty() {
        String::new()
    } else if before {
        format!("{kept}{}", spaced(edge))
    } else {
        format!("{}{kept}", spaced(edge))
    }
}

impl ChatPane {
    /// Cite: the selection becomes a citation chip at the composer's end,
    /// and its comment popover opens under it.
    pub(super) fn cite_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((message_id, text)) = self.selection().filter(|(_, t)| !t.trim().is_empty()) else { return false };
        let Some(record) = self.record(cx) else { return false };
        let Some(message) = record.messages.iter().find(|m| m.id == message_id) else { return false };
        let mut citation = links::citation(Quote {
            thread: &record.meta.id,
            message: &message.id,
            title: &record.meta.title,
            assistant: message.role == Role::Assistant,
            text: text.trim(),
            note: record.meta.note.as_ref().map(|n| n.path.as_str()),
        });
        // The words either side (T3's `prefix` and `suffix`), for the card a sent citation shows.
        let range = self.docs.get(&message_id).and_then(|doc| doc.borrow().selected_range());
        if let (Some(range), Some(doc)) = (range.clone(), self.docs.get(&message_id)) {
            let doc = doc.borrow();
            let source = doc.text();
            let (from, to) = (range.start as usize, range.end as usize);
            if let (Some(before), Some(after)) = (source.get(..from), source.get(to..)) {
                citation.fields.insert("prefix".into(), context(before, true).into());
                citation.fields.insert("suffix".into(), context(after, false).into());
            }
        }
        let link = chat_model::context::context_link(&citation.kind, &citation.id, &chat_model::context::record_label(&citation));
        self.add_records(vec![citation.clone()]);
        let current = self.composer.read(cx).text().to_owned();
        let space = if current.is_empty() || current.ends_with(char::is_whitespace) { "" } else { " " };
        let end = current.len();
        self.composer.update(cx, |editor, cx| editor.replace_range(end, end, &format!("{space}{link} "), cx));
        self.clear_selection();
        self.open_comment(citation, range.map(|r| (message_id, r)), window, cx);
        cx.notify();
        true
    }

    fn open_comment(&mut self, citation: ContextRecord, source: Option<(String, Range<u32>)>, window: &mut Window, cx: &mut Context<Self>) {
        let field = cx.new(|cx| {
            ::ui::TextareaState::new(window, cx).auto_grow(2, 8).submit_on_enter(true).placeholder("Add an optional comment...")
        });
        if let Some(comment) = citation.text("comment").filter(|c| !c.is_empty()).map(str::to_owned) {
            field.update(cx, |field, cx| field.set_value(comment, window, cx));
        }
        let subscription = cx.subscribe_in(&field, window, |this, _, event: &::ui::InputEvent, window, cx| match event {
            // Enter saves; ⌘Enter saves and sends (⇧Enter is a new line, in the field).
            ::ui::InputEvent::PressEnter { secondary, shift: false } => this.submit_comment(*secondary, window, cx),
            ::ui::InputEvent::Change => cx.notify(),
            _ => {}
        });
        let focus = field.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.citing.editing = Some(Editing { citation, field, source, _subscription: subscription });
    }

    /// The draft, as the field holds it.
    fn comment_draft(&self, cx: &App) -> Option<String> {
        self.citing.editing.as_ref().map(|e| e.field.read(cx).value().to_string())
    }

    /// Save (Enter or the button) or save and send (⌘Enter); a comment over
    /// the limit stays open, the button saying "Shorten comment".
    fn submit_comment(&mut self, send: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.comment_draft(cx) else { return };
        if draft.chars().count() > COMMENT_LIMIT {
            return;
        }
        self.save_comment(Some(draft), window, cx);
        if send {
            self.send(window, cx);
        }
    }

    /// A press outside the popover (T3's `resolveAssistantCitationCommentDismissal`):
    /// an unchanged draft closes, a changed one is saved, one over the limit stays open.
    fn dismiss_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(draft), Some(editing)) = (self.comment_draft(cx), self.citing.editing.as_ref()) else { return };
        if draft.trim() == editing.citation.text("comment").unwrap_or("").trim() {
            self.citing.editing = None;
            cx.notify();
            return;
        }
        if draft.chars().count() > COMMENT_LIMIT {
            return;
        }
        self.store_comment(draft, cx);
        cx.notify();
        let _ = window;
    }

    /// The comment kept (`Some`) or the popover cancelled (`None`, as Esc
    /// and Cancel do: the chip stays as it was); the composer takes the focus back.
    pub fn save_comment(&mut self, comment: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        match comment {
            Some(comment) => self.store_comment(comment, cx),
            None => self.citing.editing = None,
        }
        window.focus(&self.composer.focus_handle(cx), cx);
        cx.notify();
    }

    /// Closes the popover, keeping `comment` on its citation (its chip's label follows).
    fn store_comment(&mut self, comment: String, cx: &mut Context<Self>) {
        let Some(Editing { citation, .. }) = self.citing.editing.take() else { return };
        let comment: String = comment.trim().chars().take(COMMENT_LIMIT).collect();
        // Kept, changed, or (editing one saved before) cleared.
        if comment.as_str() == citation.text("comment").unwrap_or("") {
            return;
        }
        let old = chat_model::context::context_link(&citation.kind, &citation.id, &chat_model::context::record_label(&citation));
        let mut updated = citation.clone();
        if comment.is_empty() {
            updated.fields.remove("comment");
        } else {
            updated.fields.insert("comment".into(), comment.into());
        }
        let new = chat_model::context::context_link(&updated.kind, &updated.id, &chat_model::context::record_label(&updated));
        self.add_records(vec![updated]);
        let text = self.composer.read(cx).text().to_owned();
        if let Some(at) = text.find(&old) {
            self.composer.update(cx, |editor, cx| editor.replace_range(at, at + old.len(), &new, cx));
        }
    }

    /// Where the popover hangs: under the cited passage's end when it's on
    /// screen (T3's `side="bottom" align="end"`), else over its chip in the
    /// composer (`side="top"`), else over the composer's end.
    fn comment_anchor(&self, editing: &Editing, cx: &App) -> (Point<Pixels>, Anchor) {
        let pane = self.bounds.get();
        if let Some((message, range)) = &editing.source
            && let Some(end) = self.docs.get(message).and_then(|doc| doc.borrow().point_for(range.end))
            && pane.contains(&end)
        {
            // Shifted to stay in the pane, as Base UI keeps T3's in view.
            let x = end.x.min(pane.right() - px(8.)).max(pane.left() + px(POPOVER_WIDTH + 8.));
            return (point(x, end.y + chat_metrics().line_height / 2. + px(4.)), Anchor::TopRight);
        }
        let composer = self.composer.read(cx);
        let chip = chat_model::context::context_references(composer.text()).into_iter().find(|r| r.id == editing.citation.id);
        if let Some(at) = chip.and_then(|chip| composer.caret_point(chip.end as u32)) {
            let x = at.x.min(pane.right() - px(8.)).max(pane.left() + px(POPOVER_WIDTH + 8.));
            return (point(x, at.y - px(4.)), Anchor::BottomRight);
        }
        (point(pane.right() - px(16.), pane.bottom() - px(140.)), Anchor::BottomRight)
    }

    /// The comment popover (T3's `AssistantCitationCommentEditor` in its
    /// `PopoverPopup`): a growing field, the limit when it's passed, then
    /// Cancel and Save.
    pub(super) fn render_cite_popover(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let editing = self.citing.editing.as_ref()?;
        let (at, anchor) = self.comment_anchor(editing, cx);
        let too_long = editing.field.read(cx).value().chars().count() > COMMENT_LIMIT;
        let content = ::ui::Panel::popover()
            .w(px(POPOVER_WIDTH))
            .p(px(8.))
            .child(
                div()
                    .id("chat-cite-comment")
                    .flex()
                    .flex_col()
                    .capture_action(cx.listener(|this, _: &::ui::InputEscape, window, cx| {
                        this.save_comment(None, window, cx);
                        cx.stop_propagation();
                    }))
                    .child(::ui::TextArea::new(&editing.field).bare().invalid(too_long))
                    .when(too_long, |d| {
                        d.child(
                            div()
                                .pt(px(4.))
                                .px(px(4.))
                                .text_style(::ui::Type::Caption)
                                .text_color(pal.danger)
                                .child("Comments can contain up to 8,000 characters."),
                        )
                    })
                    .child(
                        div()
                            .mt(px(8.))
                            .flex()
                            .justify_end()
                            .gap(px(8.))
                            .child(div().relative().child(probe::probe("chat-cite-cancel")).child(
                                ::ui::Button::new("chat-cite-cancel").label("Cancel").outline().xsmall().on_click(cx.listener(
                                    |this, _: &ClickEvent, window, cx| this.save_comment(None, window, cx),
                                )),
                            ))
                            .child(div().relative().child(probe::probe("chat-cite-save")).child(
                                ::ui::Button::new("chat-cite-save")
                                    .label(if too_long { "Shorten comment" } else { "Save" })
                                    .primary()
                                    .xsmall()
                                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.submit_comment(false, window, cx))),
                            )),
                    ),
            );
        let pane = cx.entity().downgrade();
        Some(
            ::ui::popover_anchored("chat-cite-comment", at, anchor, content, move |window, cx| {
                let _ = pane.update(cx, |this, cx| this.dismiss_comment(window, cx));
            })
            .into_any_element(),
        )
    }

    /// The pencil on a citation chip in the composer (its `ChipAction`):
    /// the comment popover, under the passage when it's on screen.
    pub(super) fn edit_cite_at(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).text().to_owned();
        let Some(chip) = chat_model::context::context_references(&text).into_iter().find(|r| r.kind == "chat-quote" && r.start == at)
        else {
            return;
        };
        let Some(record) = self.records_for(&text).into_iter().find(|r| r.id == chip.id) else { return };
        let source = self.cited_passage(&record);
        self.open_comment(record, source, window, cx);
        cx.notify();
    }

    /// A citation's passage in this chat, when its message is drawn: the
    /// quote found again in the message's Markdown.
    fn cited_passage(&self, record: &ContextRecord) -> Option<(String, Range<u32>)> {
        let message = record.text("message")?.to_owned();
        let doc = self.docs.get(&message)?.borrow();
        let quote = record.text("text")?;
        let start = doc.text().find(quote)?;
        Some((message, start as u32..(start + quote.len()) as u32))
    }

    /// A double click on a citation chip in the composer edits its comment
    /// again (T3's pencil on `AssistantCitationChip`): the chip selected
    /// whole is a citation's.
    pub(super) fn edit_cite_at_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let editor = self.composer.read(cx);
        let selection = editor.selection();
        let (from, to) = (selection.anchor.min(selection.head) as usize, selection.anchor.max(selection.head) as usize);
        let text = editor.text().to_owned();
        let Some(chip) = chat_model::context::context_references(&text)
            .into_iter()
            .find(|r| r.kind == "chat-quote" && r.start <= from && to <= r.end && (from < to || (from > r.start && from < r.end)))
        else {
            return false;
        };
        let Some(record) = self.records_for(&text).into_iter().find(|r| r.id == chip.id) else { return false };
        let source = self.cited_passage(&record);
        self.open_comment(record, source, window, cx);
        cx.notify();
        true
    }

    /// Opens citation chip `id`'s comment field (for the checks; a double click does the same).
    pub fn edit_citation_for_test(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).text().to_owned();
        if let Some(record) = self.records_for(&text).into_iter().find(|r| r.id == id) {
            let source = self.cited_passage(&record);
            self.open_comment(record, source, window, cx);
        }
    }

    /// Whether a citation's comment field is open (for the checks).
    pub fn citing_for_test(&self) -> bool {
        self.citing.editing.is_some()
    }

    /// A click on a chip in a sent message: a chat chip opens its chat, a
    /// citation its passage.
    pub(super) fn chip_link_at(&self, message: &str, position: Point<Pixels>, cx: &App) -> Option<String> {
        let doc = self.docs.get(message)?;
        let at = doc.borrow().chip_at(position)?;
        let sent = self.record(cx)?.messages.iter().find(|m| m.id == message)?.clone();
        // Offsets in the text as drawn: a message's citations are cards, out of it.
        let drawn = (sent.role == Role::User).then(|| chat_model::context::without_citations(&sent.text)).flatten();
        let text = drawn.as_deref().unwrap_or(&sent.text);
        let reference = chat_model::context::context_references(text).into_iter().find(|r| r.start == at)?;
        let record = sent.context.as_ref()?.iter().find(|r| r.id == reference.id)?.clone();
        links::chip_target(&record)
    }

    /// A sent message's citations, as T3 draws them in the message
    /// (`AssistantCitationEmbed`'s `ResponseCard`): a card with the quote
    /// marked between the words either side, at most two lines, opening the
    /// passage it quotes, and the comment under it as text.
    pub(super) fn citation_cards(&self, message: &ChatMessage, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let records = message.context.as_ref()?;
        let cited: Vec<ContextRecord> = chat_model::context::context_references(&message.text)
            .into_iter()
            .filter(|r| r.kind == "chat-quote")
            .filter_map(|r| records.iter().find(|c| c.id == r.id).cloned())
            .collect();
        if cited.is_empty() {
            return None;
        }
        let flat = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut column = div().flex().flex_col().gap(px(10.));
        for (index, citation) in cited.iter().enumerate() {
            let quote = flat(citation.text("text").unwrap_or(""));
            let (prefix, suffix) = (citation.text("prefix").unwrap_or(""), citation.text("suffix").unwrap_or(""));
            // The whole reply quoted, or one saved before context was kept: the quote alone.
            let (shown, marked) = if prefix.is_empty() && suffix.is_empty() {
                (quote.clone(), None)
            } else {
                let lead = if prefix.is_empty() { String::new() } else { format!("…{prefix}") };
                let tail = if suffix.is_empty() { String::new() } else { format!("{suffix}…") };
                let start = lead.len();
                (format!("{lead}{quote}{tail}"), Some(start..start + quote.len()))
            };
            let mark = HighlightStyle {
                color: Some(pal.foreground),
                background_color: Some(pal.foreground.opacity(0.12)),
                ..Default::default()
            };
            let preview = StyledText::new(shown).with_highlights(marked.map(|range| (range, mark)));
            let target = links::chip_target(citation);
            let id = SharedString::from(format!("chat-cite-card-{}-{index}", message.id));
            let card = div()
                .id(id)
                .relative()
                .min_w_0()
                .rounded(px(8.))
                .bg(pal.surface_sunken)
                .hover(|s| s.bg(pal.hover))
                .px(px(10.))
                .py(px(6.))
                .text_size(px(13.))
                .line_height(px(19.))
                .text_color(pal.muted_foreground)
                .cursor_pointer()
                .child(div().line_clamp(2).child(preview))
                .child(probe::probe(&format!("chat-cite-card-{index}")))
                // Pressed, not clicked: the message's own press would start a selection.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |_, event: &ClickEvent, _, cx| {
                    let Some(target) = target.clone() else { return };
                    let options = crate::host::LinkOptions { keep: true, ..crate::host::LinkOptions::from_modifiers(event.modifiers()) };
                    cx.emit(ChatEvent::OpenLink { target, options });
                }))
                .tooltip(|window, cx| ::ui::Tip::new("Go to the quoted passage").build(window, cx));
            let comment = citation.text("comment").filter(|c| !c.trim().is_empty()).map(|c| div().mt(px(6.)).child(c.to_owned()));
            column = column.child(div().flex().flex_col().child(card).children(comment));
        }
        Some(column.into_any_element())
    }
}
