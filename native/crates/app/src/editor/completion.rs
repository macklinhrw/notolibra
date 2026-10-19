//! `[[` and `#` completion: the pickers of src/editor/wiki-completion.ts
//! and src/editor/tag-completion.ts. Matching and insertion come from
//! `note_model`; this is the state and the popup.

use gpui_kit::gpui;
use gpui::{
    AnyElement, App, IntoElement, ParentElement, Pixels, Point, SharedString, Styled, Window,
    anchored, deferred, div, prelude::*, px,
};
use crate::appearance::Colors;
use note_model::palette::Var;
use note_model::{
    completion::{WikiFile, match_wiki_files, picker_signature, picker_status, wiki_context, wiki_insertion, wiki_query},
    tags::{TagOption, match_tags, tag_candidates, tag_context, tag_insertion, tag_query},
};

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
        if count <= Self::VISIBLE {
            0
        } else {
            self.selected.saturating_sub(Self::VISIBLE - 1).min(count - Self::VISIBLE)
        }
    }
}

/// The completion for the caret, if one applies: a wiki target after `[[`,
/// else a tag after `#`. `dismissed` is a signature Escape closed.
pub fn query(
    text: &str,
    tree: &markdown::Tree,
    caret: usize,
    files: &[WikiFile],
    tags: &[TagOption],
    dismissed: Option<&str>,
    previous: Option<&Completion>,
) -> Option<Completion> {
    if let Some(query) = wiki_query(text, caret).filter(|_| wiki_context(tree, caret)) {
        let signature = picker_signature(&query);
        if dismissed == Some(signature.as_str()) {
            return None;
        }
        let rows: Vec<Row> = match_wiki_files(files, &query.query, None)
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
    let rows: Vec<Row> = match_tags(&candidates, &query.query, &[], None)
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
    position: Point<Pixels>,
    on_accept: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let row_height = completion.row_height();
    let first = completion.first_visible();
    let end = (first + Completion::VISIBLE).min(completion.rows.len());
    let on_accept = std::rc::Rc::new(on_accept);
    let rows = completion.rows[first..end].iter().enumerate().map(|(offset, row)| {
        let index = first + offset;
        let selected = index == completion.selected;
        let accept = on_accept.clone();
        let base = div()
            .id(("completion", index))
            .h(px(row_height))
            .w_full()
            .cursor_pointer()
            .rounded(px(4.))
            // `[aria-selected=true]`: the tool selection; `:hover`: the list
            // hover, its text inherited by the path and the tag's name.
            .when(selected, |row| row.bg(c[Var::ToolActiveSurface]).text_color(c[Var::ToolActiveText]))
            .hover(|row| row.bg(c[Var::ListHover]).text_color(c[Var::ListHoverText]))
            .group("completion-row")
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                accept(index, window, cx);
            });
        match completion.kind {
            Kind::Wiki => base
                .px(px(10.))
                .py(px(5.))
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(13.))
                        .when(!selected, |title| title.text_color(c[Var::Text]))
                        .group_hover("completion-row", |title| title.text_color(c[Var::ListHoverText]))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(row.title.clone()),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .when(!selected, |path| path.text_color(c[Var::Muted]))
                        .group_hover("completion-row", |path| path.text_color(c[Var::ListHoverText]))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(row.detail.clone()),
                ),
            Kind::Tag => base
                .px(px(9.))
                .flex()
                .items_center()
                .gap(px(12.))
                .child(
                    div()
                        .text_size(px(13.))
                        // `.tag-suggestion > span { color: var(--tool-active-text) }`.
                        .when(!selected, |name| name.text_color(c[Var::ToolActiveText]))
                        .group_hover("completion-row", |name| name.text_color(c[Var::ListHoverText]))
                        .whitespace_nowrap()
                        .child(row.title.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .text_size(px(11.))
                        .when(!selected, |small| small.text_color(c[Var::Muted]))
                        .group_hover("completion-row", |small| small.text_color(c[Var::ListHoverText]))
                        .child(row.detail.clone())
                        .children(row.count.map(|count| count.to_string())),
                ),
        }
    });
    let width = match completion.kind {
        Kind::Wiki => 420.,
        Kind::Tag => 360.,
    };
    let popup = div()
        .id("completion-popup")
        .occlude()
        .w(px(width))
        // `.wiki-picker`, `.tag-suggestions`.
        .bg(c[Var::Pane])
        .text_color(c[Var::Text])
        .border_1()
        .border_color(c[Var::ControlBorder])
        .rounded(px(7.))
        .shadow_lg()
        .overflow_hidden()
        .when(completion.kind == Kind::Tag, |popup| popup.p(px(4.)))
        .child(div().flex().flex_col().children(rows))
        .when(completion.kind == Kind::Wiki, |popup| {
            popup.child(
                div()
                    .border_t_1()
                    .border_color(c[Var::ControlBorder])
                    .px(px(10.))
                    .py(px(7.))
                    .text_size(px(11.))
                    .text_color(c[Var::Muted])
                    .child(completion.status.clone()),
            )
        });
    deferred(anchored().position(position).snap_to_window_with_margin(px(8.)).child(popup))
        .with_priority(1)
        .into_any_element()
}
