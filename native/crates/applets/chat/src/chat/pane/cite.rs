//! Cite (T3 Code's `AssistantSelectionToolbar` and
//! `AssistantCitationCommentEditor` at `125b619`, behaviour only): a
//! selection in a message becomes a citation chip in the composer (the
//! quoted text, the chat and message it's from, a back-link to the passage),
//! and a comment field opens over the composer for an optional note about
//! it: Enter keeps the comment, Esc or Skip leaves the chip without one.
//! The chip's label is the comment, else the quote (T3's
//! `assistantCitationLabel`).

use super::*;
use crate::chat::links::{self, Quote};

/// T3's limit on a comment.
const COMMENT_LIMIT: usize = 8_000;

#[derive(Default)]
pub(super) struct Citing {
    /// The citation whose comment is being written, and its field.
    editing: Option<(ContextRecord, Entity<::ui::TextInput>)>,
}

impl ChatPane {
    /// Cite: the selection becomes a citation chip at the composer's end,
    /// and its comment field opens.
    pub(super) fn cite_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((message_id, text)) = self.selection().filter(|(_, t)| !t.trim().is_empty()) else { return false };
        let Some(record) = self.record(cx) else { return false };
        let Some(message) = record.messages.iter().find(|m| m.id == message_id) else { return false };
        let citation = links::citation(Quote {
            thread: &record.meta.id,
            message: &message.id,
            title: &record.meta.title,
            assistant: message.role == Role::Assistant,
            text: text.trim(),
            note: record.meta.note.as_ref().map(|n| n.path.as_str()),
        });
        let link = chat_model::context::context_link(&citation.kind, &citation.id, &chat_model::context::record_label(&citation));
        self.add_records(vec![citation.clone()]);
        let current = self.composer.read(cx).text().to_owned();
        let space = if current.is_empty() || current.ends_with(char::is_whitespace) { "" } else { " " };
        let end = current.len();
        self.composer.update(cx, |editor, cx| editor.replace_range(end, end, &format!("{space}{link} "), cx));
        self.clear_selection();
        self.open_comment(citation, window, cx);
        cx.notify();
        true
    }

    fn open_comment(&mut self, citation: ContextRecord, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            ::ui::TextInput::sized("Add an optional comment…", citation.text("comment").unwrap_or(""), 13., window, cx, |_, _, _| {})
        });
        let pane = cx.entity().downgrade();
        let field = input.clone();
        input.update(cx, |input, _| {
            input.on_key(move |key, window, cx| match key {
                ::ui::InputKey::Enter { .. } => {
                    let text = field.read(cx).text(cx);
                    let _ = pane.update(cx, |this, cx| this.save_comment(Some(text), window, cx));
                    true
                }
                ::ui::InputKey::Escape => {
                    let _ = pane.update(cx, |this, cx| this.save_comment(None, window, cx));
                    true
                }
                _ => false,
            });
        });
        ::ui::focus_input(&input, window, cx);
        self.citing.editing = Some((citation, input));
    }

    /// The comment kept (`Some`) or skipped; the composer takes the focus back.
    pub fn save_comment(&mut self, comment: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some((citation, _)) = self.citing.editing.take() else { return };
        let comment: Option<String> = comment.map(|c| c.trim().chars().take(COMMENT_LIMIT).collect());
        // Kept, changed, or (editing one saved before) cleared.
        if let Some(comment) =
            comment.filter(|c| Some(c.as_str()) != citation.text("comment") && (!c.is_empty() || citation.text("comment").is_some()))
        {
            let old = chat_model::context::context_link(&citation.kind, &citation.id, &chat_model::context::record_label(&citation));
            let mut updated = citation.clone();
            if comment.is_empty() {
                updated.fields.remove("comment");
            } else {
                updated.fields.insert("comment".into(), comment.into());
            }
            let new = chat_model::context::context_link(&updated.kind, &updated.id, &chat_model::context::record_label(&updated));
            self.add_records(vec![updated]);
            // The chip's label is the comment now.
            let text = self.composer.read(cx).text().to_owned();
            if let Some(at) = text.find(&old) {
                self.composer.update(cx, |editor, cx| editor.replace_range(at, at + old.len(), &new, cx));
            }
        }
        window.focus(&self.composer.focus_handle(cx), cx);
        cx.notify();
    }

    /// The comment field, over the composer while a citation's comment is written.
    pub(super) fn render_cite_banner(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<::ui::Banner> {
        let (citation, input) = self.citing.editing.as_ref()?;
        let quote = chat_model::context::quote_label(&ContextRecord {
            fields: {
                let mut f = citation.fields.clone();
                f.remove("comment");
                f
            },
            ..citation.clone()
        });
        let field = input.clone();
        Some(
            ::ui::Banner::new("chat-cite-comment")
                .icon(::ui::Icon::new("quote").size_px(px(12.)).color(pal.muted_foreground))
                .content(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(div().font_weight(FontWeight::MEDIUM).child("Comment on the quote"))
                        .child(
                            div()
                                .text_style(::ui::Type::Caption)
                                .text_color(pal.muted_foreground)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(format!("“{quote}”")),
                        ),
                )
                .body(div().pt(px(4.)).child(::ui::TextField::input(input).xsmall().w_full()))
                .action(
                    div().relative().child(probe::probe("chat-cite-skip")).child(
                        ::ui::Button::new("chat-cite-skip")
                            .label("Skip")
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.save_comment(None, window, cx))),
                    ),
                )
                .action(div().relative().child(probe::probe("chat-cite-save")).child(
                    ::ui::Button::new("chat-cite-save").label("Save").primary().xsmall().on_click(cx.listener(
                        move |this, _: &ClickEvent, window, cx| {
                            let text = field.read(cx).text(cx);
                            this.save_comment(Some(text), window, cx);
                        },
                    )),
                )),
        )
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
        self.open_comment(record, window, cx);
        cx.notify();
        true
    }

    /// Opens citation chip `id`'s comment field (for the checks; a double click does the same).
    pub fn edit_citation_for_test(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).text().to_owned();
        if let Some(record) = self.records_for(&text).into_iter().find(|r| r.id == id) {
            self.open_comment(record, window, cx);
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
        let reference = chat_model::context::context_references(&sent.text).into_iter().find(|r| r.start == at)?;
        let record = sent.context.as_ref()?.iter().find(|r| r.id == reference.id)?.clone();
        links::chip_target(&record)
    }
}
