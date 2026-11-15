//! The suggestions strip under the note's title (`crate::note_suggest`),
//! part of [`NoteProperties`] so it sits in the note's header and edits
//! through the Properties path. Rows as Properties' own (an icon and a name
//! in the 160 px column), each suggestion a chip: a click accepts it, its ×
//! dismisses it; the heading's Dismiss dismisses the rest. Nothing is
//! written until a chip is clicked.

use super::*;
use crate::note_suggest::{SuggestState, Suggested, Suggestions};
use note_model::suggest::{Feedback, FeedbackKind};

/// What a chip suggests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuggestionKind {
    Title,
    Tag(usize),
    Related(usize),
}

impl SuggestionKind {
    pub fn key(self) -> String {
        match self {
            SuggestionKind::Title => "title".into(),
            SuggestionKind::Tag(i) => format!("tag-{i}"),
            SuggestionKind::Related(i) => format!("related-{i}"),
        }
    }
}

impl NoteProperties {
    /// A new request: what showed is replaced by "Suggesting…"; an answer
    /// to an earlier request is dropped. Its number, for [`Self::finish_suggesting`].
    pub fn start_suggesting(&mut self, cx: &mut Context<Self>) -> u64 {
        self.leave_unanswered(cx);
        self.suggest_job += 1;
        self.suggest = SuggestState::Running;
        cx.notify();
        self.suggest_job
    }

    /// The answer to request `job`, unless it was cancelled or replaced.
    pub fn finish_suggesting(&mut self, job: u64, result: Result<Suggestions, String>, cx: &mut Context<Self>) {
        if job != self.suggest_job || self.suggest != SuggestState::Running {
            return;
        }
        self.suggest = match result {
            Ok(suggestions) => {
                suggestions.record(suggestions.remaining(), Feedback::Offered(0), cx);
                SuggestState::Ready(suggestions)
            }
            Err(error) => SuggestState::Failed(error),
        };
        cx.notify();
    }

    /// The strip goes without an answer (Cancel, a failure's ×, another
    /// note opened, a new request): what was left is recorded as ignored,
    /// and a request still running is forgotten.
    pub fn clear_suggestions(&mut self, cx: &mut Context<Self>) {
        self.leave_unanswered(cx);
        self.suggest_job += 1;
        if self.suggest != SuggestState::Idle {
            self.suggest = SuggestState::Idle;
            cx.notify();
        }
    }

    /// Dismiss: the suggestions left are dismissed, and the strip goes.
    pub fn dismiss_remaining_suggestions(&mut self, cx: &mut Context<Self>) {
        if let SuggestState::Ready(suggestions) = &mut self.suggest {
            suggestions.record(suggestions.remaining(), Feedback::Dismissed, cx);
            suggestions.title = None;
            suggestions.tags.clear();
            suggestions.related.clear();
        }
        self.clear_suggestions(cx);
    }

    fn leave_unanswered(&mut self, cx: &mut Context<Self>) {
        if let SuggestState::Ready(suggestions) = &self.suggest {
            suggestions.record(suggestions.remaining(), Feedback::Ignored, cx);
        }
    }

    pub fn suggestions(&self) -> &SuggestState {
        &self.suggest
    }

    pub fn suggesting(&self) -> bool {
        self.suggest == SuggestState::Running
    }

    /// Where a chip was drawn (verification runs).
    pub fn suggestion_bounds_for_test(&self, kind: SuggestionKind) -> Option<Bounds<Pixels>> {
        self.suggest_bounds.borrow().get(&kind.key()).copied()
    }

    /// The strip's bounds (verification runs' pictures).
    pub fn suggestions_bounds_for_test(&self) -> Option<Bounds<Pixels>> {
        self.suggest_bounds.borrow().get("strip").copied()
    }

    /// Accepts a suggestion: the title renames the note (the pane's rename,
    /// links rewritten); a tag or related note joins its list through the
    /// Properties path. It leaves the strip either way; the strip goes when
    /// nothing is left.
    pub fn accept_suggestion(&mut self, kind: SuggestionKind, cx: &mut Context<Self>) {
        let SuggestState::Ready(suggestions) = &mut self.suggest else { return };
        match kind {
            SuggestionKind::Title => {
                let Some(title) = suggestions.title.take() else { return };
                suggestions.record(vec![Suggested { kind: FeedbackKind::Title, value: title.clone(), new: None }], Feedback::Accepted, cx);
                self.title_error.clear();
                cx.emit(PropertiesEvent::Rename(title));
            }
            SuggestionKind::Tag(i) => {
                if i >= suggestions.tags.len() {
                    return;
                }
                let tag = suggestions.tags.remove(i);
                suggestions.record(vec![Suggested::tag(&tag)], Feedback::Accepted, cx);
                let result = note_model::suggest::add_list_values(&self.content, "tags", &[tag.name]);
                self.act(result, cx);
            }
            SuggestionKind::Related(i) => {
                if i >= suggestions.related.len() {
                    return;
                }
                let related = suggestions.related.remove(i);
                suggestions.record(vec![Suggested::related(&related)], Feedback::Accepted, cx);
                let result = note_model::suggest::add_list_values(&self.content, "related", &[related.link]);
                self.act(result, cx);
            }
        }
        self.prune(cx);
    }

    /// Accepts every suggestion left: the tags and related notes in one
    /// write through the Properties path, then the title's rename (which
    /// saves that write first).
    pub fn accept_all_suggestions(&mut self, cx: &mut Context<Self>) {
        let SuggestState::Ready(suggestions) = &mut self.suggest else { return };
        suggestions.record(suggestions.remaining(), Feedback::Accepted, cx);
        let title = suggestions.title.take();
        let tags: Vec<String> = suggestions.tags.drain(..).map(|t| t.name).collect();
        let related: Vec<String> = suggestions.related.drain(..).map(|r| r.link).collect();
        let mut header = Ok(self.content.clone());
        if !tags.is_empty() {
            header = header.and_then(|h| note_model::suggest::add_list_values(&h, "tags", &tags));
        }
        if !related.is_empty() {
            header = header.and_then(|h| note_model::suggest::add_list_values(&h, "related", &related));
        }
        if !tags.is_empty() || !related.is_empty() {
            self.act(header, cx);
        }
        if let Some(title) = title {
            self.title_error.clear();
            cx.emit(PropertiesEvent::Rename(title));
        }
        self.prune(cx);
    }

    /// Dismisses one suggestion; nothing is written.
    pub fn dismiss_suggestion(&mut self, kind: SuggestionKind, cx: &mut Context<Self>) {
        let SuggestState::Ready(suggestions) = &mut self.suggest else { return };
        let gone = match kind {
            SuggestionKind::Title => suggestions.title.take().map(|title| Suggested { kind: FeedbackKind::Title, value: title, new: None }),
            SuggestionKind::Tag(i) if i < suggestions.tags.len() => Some(Suggested::tag(&suggestions.tags.remove(i))),
            SuggestionKind::Related(i) if i < suggestions.related.len() => Some(Suggested::related(&suggestions.related.remove(i))),
            _ => None,
        };
        if let Some(gone) = gone {
            suggestions.record(vec![gone], Feedback::Dismissed, cx);
        }
        self.prune(cx);
    }

    fn prune(&mut self, cx: &mut Context<Self>) {
        if matches!(&self.suggest, SuggestState::Ready(s) if s.is_empty()) {
            self.suggest = SuggestState::Idle;
        }
        cx.notify();
    }

    /// The strip, while there is something to show.
    pub(super) fn render_suggestions(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pal = self.pal;
        let note_theme = crate::editor::theme::Theme::current(cx);
        self.suggest_bounds.borrow_mut().clear();
        let state = self.suggest.clone();
        let (status, action): (Option<AnyElement>, AnyElement) = match &state {
            SuggestState::Idle => return None,
            SuggestState::Running => (
                Some(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(::ui::Spinner::new("suggest-spinner").color(pal.document_secondary))
                        .child("Suggesting a title, tags and related notes…")
                        .into_any_element(),
                ),
                ::ui::Button::new("suggest-cancel")
                    .label("Cancel")
                    .quiet()
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| this.clear_suggestions(cx)))
                    .into_any_element(),
            ),
            SuggestState::Failed(error) => (
                Some(div().text_color(pal.warning).child(format!("Couldn’t suggest: {error}")).into_any_element()),
                ::ui::Button::new("suggest-dismiss")
                    .icon("x")
                    .quiet()
                    .small()
                    .tooltip("Dismiss")
                    .on_click(cx.listener(|this, _, _, cx| this.clear_suggestions(cx)))
                    .into_any_element(),
            ),
            SuggestState::Ready(_) => (
                None,
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        ::ui::Button::new("suggest-accept-all")
                            .label("Accept all")
                            .leading(::ui::Icon::new("check-check"))
                            .outline()
                            .small()
                            .tooltip("Accept every suggestion left")
                            .on_click(cx.listener(|this, _, _, cx| this.accept_all_suggestions(cx))),
                    )
                    .child(
                        ::ui::Button::new("suggest-dismiss")
                            .label("Dismiss")
                            .quiet()
                            .small()
                            .tooltip("Dismiss the remaining suggestions")
                            .on_click(cx.listener(|this, _, _, cx| this.dismiss_remaining_suggestions(cx))),
                    )
                    .into_any_element(),
            ),
        };
        let heading = div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .text_color(pal.document_secondary)
                    .child(::ui::Icon::new("sparkles").color(pal.document_secondary))
                    .child("Suggestions"),
            )
            .child(action);
        let mut rows: Vec<AnyElement> = Vec::new();
        if let SuggestState::Ready(suggestions) = &state {
            if let Some(title) = &suggestions.title {
                let chip = self.suggestion_chip(SuggestionKind::Title, title.clone(), cx);
                rows.push(self.suggestion_row("suggest-row-title", "text-cursor-input", "title", vec![chip]));
            }
            if !suggestions.tags.is_empty() {
                let chips = suggestions
                    .tags
                    .iter()
                    .enumerate()
                    .map(|(i, tag)| {
                        self.suggestion_chip(
                            SuggestionKind::Tag(i),
                            if tag.existing { tag.name.clone() } else { format!("{} · new", tag.name) },
                            cx,
                        )
                    })
                    .collect();
                rows.push(self.suggestion_row("suggest-row-tags", "tags", "tags", chips));
            }
            if !suggestions.related.is_empty() {
                let chips = suggestions
                    .related
                    .iter()
                    .enumerate()
                    .map(|(i, related)| self.suggestion_chip(SuggestionKind::Related(i), related.title.clone(), cx))
                    .collect();
                rows.push(self.suggestion_row("suggest-row-related", "link", "related", chips));
            }
        }
        let bounds = self.suggest_bounds.clone();
        Some(
            div()
                .id("note-suggestions")
                .relative()
                .mb(px(22.))
                .px(px(12.))
                .py(px(8.))
                .ml(px(-12.))
                // As the note draws its own boxes (block embeds): the note theme's
                // border and its pane behind, so the strip belongs to the page.
                .rounded(px(6.))
                .border_1()
                .border_color(note_theme.border)
                .bg(note_theme.pane.opacity(0.88))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    canvas(
                        move |b, _, _| {
                            bounds.borrow_mut().insert("strip".into(), b);
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full(),
                )
                .child(heading)
                .children(status.map(|status| div().text_color(pal.document_secondary).pb(px(4.)).child(status)))
                .children(rows)
                .into_any_element(),
        )
    }

    /// A row as Properties draws one: the icon and name, then the chips.
    fn suggestion_row(&self, id: &'static str, glyph: &'static str, name: &'static str, chips: Vec<AnyElement>) -> AnyElement {
        let pal = self.pal;
        div()
            .id(id)
            .flex()
            .items_start()
            .gap(px(12.))
            .min_h(px(36.))
            .py(px(3.))
            .child(
                // Properties' 160 px column, less the strip's border, so
                // the chips line up with the values below.
                div()
                    .w(px(159.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .pt(px(4.))
                    .text_color(pal.document_secondary)
                    .child(::ui::Icon::new(glyph).color(pal.document_secondary))
                    .child(name),
            )
            .child(div().flex_1().min_w_0().flex().flex_wrap().items_center().gap(px(5.)).py(px(3.)).children(chips))
            .into_any_element()
    }

    /// A suggestion: + and its text, in the document's neutral colours (an
    /// accepted value takes the link colours of Properties' chips).
    fn suggestion_chip(&self, kind: SuggestionKind, text: String, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.pal;
        let bounds = self.suggest_bounds.clone();
        let key = kind.key();
        let (accept, dismiss) = (cx.entity(), cx.entity());
        div()
            .relative()
            .max_w_full()
            .child(
                canvas(
                    move |b, _, _| {
                        bounds.borrow_mut().insert(key.clone(), b);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(
                ::ui::Chip::new(SharedString::from(format!("suggest-{}", kind.key())), text)
                    .large()
                    .icon("plus")
                    .colors(pal.document_foreground.opacity(0.07), pal.document_foreground)
                    .max_w_full()
                    .on_click(move |_, _, cx| accept.update(cx, |this, cx| this.accept_suggestion(kind, cx)))
                    .on_remove(move |_, _, cx| dismiss.update(cx, |this, cx| this.dismiss_suggestion(kind, cx))),
            )
            .into_any_element()
    }
}
