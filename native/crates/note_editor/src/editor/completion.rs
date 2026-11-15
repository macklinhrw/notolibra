//! `[[` and `#` completion: the pickers of src/editor/wiki-completion.ts
//! and src/editor/tag-completion.ts. Matching and insertion come from
//! `note_model`; this is the state and the popup.

use crate::appearance::Colors;
use gpui::{AnyElement, App, ParentElement, SharedString, Styled, Window, div, prelude::*, px};
use gpui_kit::gpui;
use note_model::{
    completion::{
        CompletionRanking, WikiFile, match_wiki_files, picker_signature, picker_status, wiki_context, wiki_insertion, wiki_query,
    },
    tags::{TagOption, match_tags, tag_candidates, tag_context, tag_insertion, tag_query},
};
use ui::StyledExt as _;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Wiki,
    Tag,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub title: SharedString,
    pub detail: SharedString,
    pub count: Option<usize>,
    pub from: usize,
    pub to: usize,
    pub insert: String,
    pub caret: usize,
}

#[derive(Clone, Debug)]
pub struct Completion {
    pub kind: Kind,
    /// `${from}:${query}`: Escape dismisses this exact query.
    pub signature: String,
    pub rows: Vec<Row>,
    pub selected: usize,
    pub status: String,
    /// Where the query starts (after `[[` or `#`): the popup hangs below
    /// it, so it stays put while the query is typed.
    pub anchor: usize,
}

impl Completion {
    /// Rows visible at once (`Math.min(7, count)` in both pickers).
    pub const VISIBLE: usize = 7;

    pub fn row_height(&self) -> f32 {
        match self.kind {
            Kind::Wiki => 42.,
            Kind::Tag => 36.,
        }
    }

    /// The first visible row, keeping the selection in view.
    pub fn first_visible(&self) -> usize {
        let count = self.rows.len();
        if count <= Self::VISIBLE { 0 } else { self.selected.saturating_sub(Self::VISIBLE - 1).min(count - Self::VISIBLE) }
    }
}

/// The completion for the caret, if one applies: a wiki target after `[[`,
/// else a tag after `#`. `dismissed` is a signature Escape closed.
/// `ranking` (open notes first, then the newest: `completionRanking`) is
/// built only once a query is open.
#[allow(clippy::too_many_arguments)]
pub fn query(
    text: &str,
    tree: &markdown::Tree,
    caret: usize,
    files: &[WikiFile],
    tags: &[TagOption],
    dismissed: Option<&str>,
    previous: Option<&Completion>,
    ranking: impl FnOnce() -> CompletionRanking,
) -> Option<Completion> {
    if let Some(query) = wiki_query(text, caret).filter(|_| wiki_context(tree, caret)) {
        let signature = picker_signature(&query);
        if dismissed == Some(signature.as_str()) {
            return None;
        }
        let ranking = ranking();
        let rows: Vec<Row> = match_wiki_files(files, &query.query, Some(&ranking))
            .into_iter()
            .map(|file| {
                let insertion = wiki_insertion(file, &query);
                Row {
                    title: file.name.clone().into(),
                    detail: file.path.clone().into(),
                    count: None,
                    from: insertion.from,
                    to: insertion.to,
                    insert: insertion.insert,
                    caret: insertion.caret,
                }
            })
            .collect();
        let selected = keep_selection(previous, Kind::Wiki, &signature, rows.len());
        let status = picker_status(rows.len(), false, None);
        return Some(Completion { kind: Kind::Wiki, signature, rows, selected, status, anchor: query.from });
    }
    let query = tag_query(text, caret).filter(|_| tag_context(text, caret, tree))?;
    let signature = format!("{}:{}", query.from, query.query);
    if dismissed == Some(signature.as_str()) {
        return None;
    }
    // Don't offer the unfinished token as its own best match.
    let candidates: Vec<TagOption> = tag_candidates(tags, &query.query).into_iter().cloned().collect();
    let ranking = ranking();
    let rows: Vec<Row> = match_tags(&candidates, &query.query, &[], Some(&ranking))
        .into_iter()
        .map(|tag| {
            let insertion = tag_insertion(&query, &tag.name);
            Row {
                title: format!("#{}", tag.name).into(),
                detail: tag.path.clone().unwrap_or_default().into(),
                count: Some(tag.count),
                from: insertion.from,
                to: insertion.to,
                insert: insertion.insert,
                caret: insertion.caret,
            }
        })
        .collect();
    if rows.is_empty() {
        return None;
    }
    let selected = keep_selection(previous, Kind::Tag, &signature, rows.len());
    Some(Completion { kind: Kind::Tag, signature, rows, selected, status: String::new(), anchor: query.from })
}

/// The selection resets when the query changes; otherwise it is kept.
fn keep_selection(previous: Option<&Completion>, kind: Kind, signature: &str, count: usize) -> usize {
    match previous {
        Some(p) if p.kind == kind && p.signature == signature => p.selected.min(count.saturating_sub(1)),
        _ => 0,
    }
}

/// The popup, anchored below the caret (`position`, window coordinates).
pub fn render(
    completion: &Completion,
    c: &Colors,
    at: crate::popup_place::Anchor,
    on_accept: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let u = crate::app_theme::ui_colors(c);
    let first = completion.first_visible();
    let end = (first + Completion::VISIBLE).min(completion.rows.len());
    let on_accept = std::rc::Rc::new(on_accept);
    // Rows choose on press, so the editor keeps its caret.
    let rows = completion.rows[first..end].iter().enumerate().map(|(offset, row)| {
        let index = first + offset;
        let accept = on_accept.clone();
        let item = ::ui::MenuRow::new(("completion", index), row.title.clone())
            .active(index == completion.selected)
            .on_press(move |_, window, cx| accept(index, window, cx));
        match completion.kind {
            Kind::Wiki => item.icon("file-text").description(row.detail.clone()),
            Kind::Tag => item.icon("hash").detail(row.detail.clone()).when_some(row.count, |item, count| item.hint(count.to_string())),
        }
    });
    let width = match completion.kind {
        Kind::Wiki => 420.,
        Kind::Tag => 360.,
    };
    let popup = ::ui::floating_surface(&u)
        .id("completion-popup")
        .occlude()
        .w(px(width))
        .p(px(4.))
        .child(div().flex().flex_col().children(rows))
        .when(completion.kind == Kind::Wiki, |popup| {
            popup.child(
                div()
                    .mt(px(4.))
                    .px(px(8.))
                    .pt(px(6.))
                    .pb(px(2.))
                    .border_t_1()
                    .border_color(u.border)
                    .text_style(::ui::Type::Caption)
                    .text_color(u.muted_foreground)
                    .child(completion.status.clone()),
            )
        });
    crate::popup_place::place(popup, at)
}
