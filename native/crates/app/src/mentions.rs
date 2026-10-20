//! Linked and Unlinked mentions below a note: `src/components/LinkedMentions.tsx`
//! and `UnlinkedMentions.tsx`, placed as `src/workspace/NotePane.tsx` places
//! them, with the `.linked-mentions` styles of `src/styles.css` (dark theme;
//! DESIGN.md's "Mention rows"). The note pane hosts the view below the
//! editor's text (`NoteEditor::set_footer`; hidden while a bullet is
//! focused) and fills it from `crate::reference_index` off the UI thread.
//!
//! Per pane, as the pane state keeps them: whether each section is
//! collapsed (Linked open, Unlinked folded at first) and the sort order.
//! Per note, as the component's own state: each section's filter, row limit
//! and folded groups.

use std::cell::{OnceCell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use crate::icons::{self, icon};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{
    Backspace, Delete, Enter, Escape, Input, InputEvent, InputState, MoveDown, MoveUp,
};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Sizable as _, Size};
use gpui_kit::{prelude::FluentBuilder as _, *};
use note_model::mentions::{MentionGroup, NoteDates, PreviewRun, SORT_OPTIONS, SortOrder, preview_runs, sort_mention_groups};
use note_model::references::{MentionExcerpt, merge_mention_previews};

use crate::reference_index::Linked;
use note_model::palette::Var;

/// The palette roles the mentions use (`crate::appearance`), read as each
/// render starts.
#[derive(Clone, Copy)]
struct Pal {
    /// `.linked-mentions { color: var(--mention-text) }`.
    text: Hsla,
    /// `--note-muted` inside `.linked-mentions`: `--note-secondary`.
    muted: Hsla,
    /// `--mention-link`: source names and links in previews.
    link: Hsla,
    /// `--note-link`: Show more, the filter's focus outline.
    note_link: Hsla,
    /// `--note-text`: the filter's text.
    note_text: Hsla,
    /// `--mention-match-text`.
    match_text: Hsla,
    /// `.mention-match`: `color-mix(in srgb, var(--note-link) 20%, transparent)`.
    match_tint: Hsla,
    /// `--border`.
    border: Hsla,
    /// `--hover` and `--hover-text`: the generic button hover.
    hover: Hsla,
    hover_text: Hsla,
    /// `--mention-hover`: a hovered row.
    row_hover: Hsla,
    /// `--note-list-guide`.
    guide: Hsla,
    /// `--note-code`.
    code: Hsla,
}

impl Pal {
    fn new(cx: &App) -> Pal {
        let c = crate::appearance::colors(cx);
        let link = c.palette()[Var::NoteLink];
        Pal {
            text: c[Var::MentionText],
            muted: c[Var::NoteSecondary],
            link: c[Var::MentionLink],
            note_link: c[Var::NoteLink],
            note_text: c[Var::NoteText],
            match_text: c[Var::MentionMatchText],
            match_tint: crate::appearance::hsla(note_model::palette::mix(link, 0.2, note_model::palette::Color::TRANSPARENT)),
            border: c[Var::Border],
            hover: c[Var::Hover],
            hover_text: c[Var::HoverText],
            row_hover: c[Var::MentionHover],
            guide: c.list_guide(crate::appearance::settings(cx).indentation_guides),
            code: c[Var::NoteCode],
        }
    }
}

/// `LinkedMentions`' first page of rows and each "Show more mentions" step.
const PAGE: usize = 40;

/// What the mentions ask the note pane to do.
pub enum MentionsEvent {
    /// Open `path` at `offset` (`openMention`); `separate` for ⌘-click,
    /// which asks for a new tab (`linkOptions`).
    Open { path: String, offset: usize, separate: bool },
}

impl EventEmitter<MentionsEvent> for MentionsView {}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Linked,
    Unlinked,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Linked => "linked",
            Kind::Unlinked => "unlinked",
        }
    }
}

/// A mention row: one displayed block.
struct Row {
    excerpt: MentionExcerpt,
    context: SharedString,
    /// `${path} ${context.join(' ')} ${snippet}`, lowercased, for the filter.
    haystack: String,
    runs: OnceCell<Vec<PreviewRun>>,
}

struct Group {
    path: String,
    title: SharedString,
    folder: Option<SharedString>,
    rows: Vec<Row>,
}

impl Group {
    fn new(group: &MentionGroup) -> Group {
        let rows = merge_mention_previews(&group.mentions)
            .into_iter()
            .map(|excerpt| {
                let haystack = format!("{} {} {}", group.path, excerpt.context.join(" "), excerpt.snippet).to_lowercase();
                Row { context: excerpt.context.join(" › ").into(), haystack, excerpt, runs: OnceCell::new() }
            })
            .collect();
        let folder = group.path.contains('/').then(|| {
            let parts: Vec<&str> = group.path.split('/').collect();
            SharedString::from(parts[..parts.len() - 1].join(" / "))
        });
        Group { path: group.path.clone(), title: group.title.clone().into(), folder, rows }
    }
}

/// The rows of `groups`, in `order`. Built on a background thread: a note
/// with 30,000 linked mentions took tens of milliseconds on the main thread
/// after every autosave, stalling typing (October 20, 2026).
fn build_groups(groups: &[MentionGroup], order: Option<(&std::collections::HashMap<String, NoteDates>, SortOrder)>) -> Vec<Group> {
    let indices: Vec<usize> = match order {
        Some((dates, order)) => sort_mention_groups(groups, dates, order),
        None => (0..groups.len()).collect(),
    };
    indices.into_iter().map(|index| Group::new(&groups[index])).collect()
}

/// Drops replaced rows on a background thread (30,000 groups' strings).
fn drop_later(groups: Vec<Group>, cx: &App) {
    if !groups.is_empty() {
        cx.background_executor().spawn(async move { drop(groups) }).detach();
    }
}

/// One section's data and its per-note state.
struct Section {
    groups: Vec<Group>,
    /// Displayed blocks across groups.
    count: usize,
    ready: bool,
    error: Option<SharedString>,
    query: Entity<InputState>,
    terms: Vec<String>,
    limit: usize,
    folded: HashSet<String>,
}

impl Section {
    fn new(kind: Kind, window: &mut Window, cx: &mut Context<MentionsView>) -> Section {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Filter mentions…"));
        cx.subscribe_in(&query, window, move |this, state, event: &InputEvent, _, cx| {
            if let InputEvent::Change = event {
                let text = state.read(cx).value().to_string();
                let section = this.section_mut(kind);
                section.terms = text.to_lowercase().split_whitespace().map(str::to_owned).collect();
                section.limit = PAGE;
                cx.notify();
            }
        })
        .detach();
        Section { groups: Vec::new(), count: 0, ready: false, error: None, query, terms: Vec::new(), limit: PAGE, folded: HashSet::new() }
    }

    /// Shows `groups` (from [`build_groups`]), returning the old ones, so
    /// the caller can drop them off the main thread.
    fn set_groups(&mut self, groups: Vec<Group>) -> Vec<Group> {
        self.count = groups.iter().map(|group| group.rows.len()).sum();
        self.ready = true;
        std::mem::replace(&mut self.groups, groups)
    }

    /// The groups and rows the filter keeps (`filtered`).
    fn filtered(&self) -> Vec<(usize, Vec<usize>)> {
        self.groups
            .iter()
            .enumerate()
            .filter_map(|(index, group)| {
                let rows: Vec<usize> =
                    (0..group.rows.len()).filter(|&row| self.terms.iter().all(|term| group.rows[row].haystack.contains(term.as_str()))).collect();
                (!rows.is_empty()).then_some((index, rows))
            })
            .collect()
    }
}

/// The mentions below a note.
pub struct MentionsView {
    /// The theme's roles and the note font at the last render.
    pal: Pal,
    body_font: SharedString,
    target: Option<String>,
    linked: Section,
    unlinked: Section,
    /// The index's answer for the note, kept to sort again.
    source: Linked,
    sort: SortOrder,
    linked_collapsed: bool,
    unlinked_collapsed: bool,
    /// Rows drawn at the last paint (path, offset, bounds), for verification runs.
    rows: Rc<RefCell<Vec<(String, usize, Bounds<Pixels>)>>>,
    /// The view's own bounds when the rows were recorded.
    root: Rc<std::cell::Cell<Bounds<Pixels>>>,
    mono: SharedString,
}

impl MentionsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Redraw with a new theme or note font (`crate::appearance`).
        cx.observe_global::<crate::appearance::Appearance>(|_, cx| cx.notify()).detach();
        let linked = Section::new(Kind::Linked, window, cx);
        let unlinked = Section::new(Kind::Unlinked, window, cx);
        MentionsView {
            pal: Pal::new(cx),
            body_font: crate::editor::theme::body_family(crate::appearance::settings(cx).font_family),
            target: None,
            linked,
            unlinked,
            source: Linked::default(),
            sort: SortOrder::ModifiedDesc,
            linked_collapsed: false,
            unlinked_collapsed: true,
            rows: Default::default(),
            root: Default::default(),
            mono: crate::editor::theme::mono_family(cx),
        }
    }

    fn section_mut(&mut self, kind: Kind) -> &mut Section {
        match kind {
            Kind::Linked => &mut self.linked,
            Kind::Unlinked => &mut self.unlinked,
        }
    }

    /// Shows another note's mentions: each section's filter, limit and
    /// folding start over (`key={mentions:${path}}`); collapse and sort stay.
    pub fn set_target(&mut self, target: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.target == target {
            return;
        }
        self.target = target;
        self.source = Linked::default();
        for kind in [Kind::Linked, Kind::Unlinked] {
            let section = self.section_mut(kind);
            section.groups.clear();
            section.count = 0;
            section.ready = false;
            section.error = None;
            section.terms.clear();
            section.limit = PAGE;
            section.folded.clear();
            let query = section.query.clone();
            query.update(cx, |state, cx| state.set_value("", window, cx));
        }
        cx.notify();
    }

    /// The note's incoming mentions, from the reference index, with their
    /// rows built in `sorted`'s order.
    fn set_linked(&mut self, target: &str, linked: Linked, (sorted, groups): (SortOrder, Vec<Group>), cx: &mut Context<Self>) {
        if self.target.as_deref() != Some(target) {
            return;
        }
        self.source = linked;
        // The sort changed while they were built.
        let groups = if sorted == self.sort { groups } else { build_groups(&self.source.groups, Some((&self.source.dates, self.sort))) };
        drop_later(self.linked.set_groups(groups), cx);
        cx.notify();
    }

    /// Unlinked name mentions of the note, from the reference index.
    fn set_unlinked(&mut self, target: &str, groups: Vec<Group>, cx: &mut Context<Self>) {
        if self.target.as_deref() != Some(target) {
            return;
        }
        drop_later(self.unlinked.set_groups(groups), cx);
        cx.notify();
    }

    fn set_sort(&mut self, sort: SortOrder, cx: &mut Context<Self>) {
        self.sort = sort;
        if self.linked.ready {
            let groups = build_groups(&self.source.groups, Some((&self.source.dates, sort)));
            drop_later(self.linked.set_groups(groups), cx);
        }
        cx.notify();
    }

    /// The counts each section shows (none until ready), for verification runs.
    pub fn counts_for_test(&self) -> (Option<usize>, Option<usize>) {
        (self.linked.ready.then_some(self.linked.count), self.unlinked.ready.then_some(self.unlinked.count))
    }

    /// The rows drawn: source path, offset, and bounds relative to the
    /// view's top-left (GPUI Fast can reuse a clean view's prepaint at a new
    /// position without running its canvases again, so absolute bounds go
    /// stale; the editor knows where the footer is now).
    pub fn rows_for_test(&self) -> Vec<(String, usize, Bounds<Pixels>)> {
        let root = self.root.get().origin;
        self.rows.borrow().iter().map(|(path, at, b)| (path.clone(), *at, Bounds::new(point(b.origin.x - root.x, b.origin.y - root.y), b.size))).collect()
    }

    /// Expands or collapses the Unlinked section, for verification runs.
    pub fn set_unlinked_collapsed_for_test(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        self.unlinked_collapsed = collapsed;
        cx.notify();
    }

    fn open(&mut self, path: String, offset: usize, separate: bool, cx: &mut Context<Self>) {
        cx.emit(MentionsEvent::Open { path, offset, separate });
    }
}

/// The CSS `button` base: a transparent 1px border and 6px corners, the
/// `--hover` background with `--hover-text` on hover.
fn button(id: impl Into<ElementId>, pal: Pal) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .border_1()
        .border_color(transparent_black())
        .rounded(px(6.))
        .cursor_pointer()
        .hover(move |style| style.bg(pal.hover).text_color(pal.hover_text))
}

/// `button.icon-button`: 30px square, 5px padding, `--muted`.
fn icon_button(id: impl Into<ElementId>, name: &str, pal: Pal) -> Stateful<Div> {
    button(id, pal).justify_center().size(px(icons::boxes::ICON_BUTTON)).p(px(5.)).text_color(pal.muted).child(icon(name, icons::DEFAULT, pal.muted))
}

impl MentionsView {
    fn render_section(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.pal;
        let collapsed = match kind {
            Kind::Linked => self.linked_collapsed,
            Kind::Unlinked => self.unlinked_collapsed,
        };
        let section = match kind {
            Kind::Linked => &self.linked,
            Kind::Unlinked => &self.unlinked,
        };
        let label = match kind {
            Kind::Linked => "Linked mentions",
            Kind::Unlinked => "Unlinked mentions",
        };
        let (count, ready) = (section.count, section.ready);
        let has_expanded = section.groups.iter().any(|group| !section.folded.contains(&group.path));
        let fold_all = format!("{} all {} mentions", if has_expanded { "Collapse" } else { "Expand" }, kind.name());
        let heading_group = SharedString::from(format!("mentions-heading-{}", kind.name()));
        let heading = button(SharedString::from(format!("mentions-heading-{}", kind.name())), pal)
            .group(heading_group.clone())
            .flex_1()
            .min_w_0()
            .gap(px(8.))
            .text_size(px(16.))
            .line_height(px(24.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(icon(if collapsed { "chevron-right" } else { "chevron-down" }, icons::DEFAULT, pal.muted))
            .child(label)
            .when(ready, |this| {
                this.child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(pal.muted)
                        .group_hover(heading_group.clone(), move |s| s.text_color(pal.hover_text))
                        .child(count.to_string()),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                match kind {
                    Kind::Linked => this.linked_collapsed = !this.linked_collapsed,
                    Kind::Unlinked => this.unlinked_collapsed = !this.unlinked_collapsed,
                }
                cx.notify();
            }));
        let sort = self.sort;
        let entity = cx.entity();
        let sort_button = (kind == Kind::Linked && count > 0).then(|| {
            Button::new("mentions-sort")
                .ghost()
                .with_size(Size::Small)
                .size(px(30.))
                .p(px(5.))
                .tooltip(format!("Sort: {}", sort.label()))
                .child(icon("arrow-down-wide-narrow", icons::DEFAULT, pal.muted))
                .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                    for (order, label) in SORT_OPTIONS {
                        let entity = entity.clone();
                        menu = menu.item(PopupMenuItem::new(label).checked(order == sort).on_click(move |_, _, cx| {
                            entity.update(cx, |this, cx| this.set_sort(order, cx));
                        }));
                    }
                    menu
                })
        });
        let fold_button = (!collapsed && count > 0).then(|| {
            icon_button(SharedString::from(format!("mentions-fold-{}", kind.name())), if has_expanded { "chevrons-down-up" } else { "chevrons-up-down" }, pal)
                .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(fold_all.clone()).build(window, cx))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let section = this.section_mut(kind);
                    if section.groups.iter().any(|group| !section.folded.contains(&group.path)) {
                        section.folded = section.groups.iter().map(|group| group.path.clone()).collect();
                    } else {
                        section.folded.clear();
                    }
                    cx.notify();
                }))
        });
        let toolbar = div().flex().items_center().gap(px(8.)).child(heading).children(sort_button).children(fold_button);
        let mut body: Vec<AnyElement> = Vec::new();
        if !collapsed {
            body = self.render_body(kind, window, cx);
        }
        // `.linked-mentions`: a rule across the 700px column, 20px above the
        // toolbar, 64px below the section.
        div()
            .flex()
            .flex_col()
            .child(div().h(px(1.)).mx(px(-8.)).bg(pal.border))
            .child(div().pt(px(20.)).child(toolbar))
            .children(body)
            .child(div().h(px(64.)))
            .into_any_element()
    }

    fn render_body(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let pal = self.pal;
        let mono = self.mono.clone();
        let section = match kind {
            Kind::Linked => &self.linked,
            Kind::Unlinked => &self.unlinked,
        };
        let mut out: Vec<AnyElement> = Vec::new();
        let empty = |text: SharedString| div().mx(px(24.)).mt(px(14.)).text_color(pal.muted).child(text).into_any_element();
        if section.count > 0 {
            // `.mentions-search`.
            let focused = section.query.read(cx).focus_handle(cx).is_focused(window);
            out.push(
                div()
                    .mt(px(16.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(8.))
                    .py(px(5.))
                    .border_1()
                    .rounded(px(5.))
                    .border_color(if focused { pal.note_link } else { pal.border })
                    .text_color(pal.muted)
                    .child(icon("search", icons::NAV, pal.muted))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&section.query)
                                .appearance(false)
                                .with_size(Size::Small)
                                .w_full()
                                .px_0()
                                .py_0()
                                .h(px(21.))
                                .text_size(px(14.))
                                .line_height(px(21.))
                                .text_color(pal.note_text),
                        ),
                    )
                    .into_any_element(),
            );
        }
        if let Some(error) = &section.error {
            out.push(empty(error.clone()));
            return out;
        }
        if !section.ready {
            out.push(empty("Finding mentions…".into()));
            return out;
        }
        if section.count == 0 {
            out.push(empty(match kind {
                Kind::Linked => "Notes that link here will appear here.".into(),
                Kind::Unlinked => "No unlinked mentions of this note’s name or aliases.".into(),
            }));
            return out;
        }
        let filtered = section.filtered();
        if filtered.is_empty() {
            out.push(empty("No mentions match your filter.".into()));
            return out;
        }
        // `visible`: at most `limit` rows, a folded group counting one.
        let mut remaining = section.limit as isize;
        let mut total = 0usize;
        for (index, rows) in &filtered {
            total += if section.folded.contains(&section.groups[*index].path) { 1 } else { rows.len() };
        }
        for (position, (index, rows)) in filtered.iter().enumerate() {
            if remaining <= 0 {
                break;
            }
            let group = &section.groups[*index];
            let folded = section.folded.contains(&group.path);
            let shown: Vec<usize> = rows.iter().copied().take(remaining.max(0) as usize).collect();
            remaining -= if folded { 1 } else { shown.len() as isize };
            out.push(self.render_group(kind, group, folded, &shown, position == 0, &mono, cx));
        }
        if total > section.limit {
            out.push(
                div()
                    .mt(px(20.))
                    .ml(px(26.))
                    .child(
                        button(SharedString::from(format!("mentions-more-{}", kind.name())), pal)
                            .py(px(4.))
                            .text_color(pal.note_link)
                            .child("Show more mentions")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.section_mut(kind).limit += PAGE;
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            );
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn render_group(&self, kind: Kind, group: &Group, folded: bool, shown: &[usize], first: bool, mono: &SharedString, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.pal;
        let path = group.path.clone();
        let fold_path = path.clone();
        let first_offset = group.rows.first().map_or(0, |row| row.excerpt.from);
        let open_path = path.clone();
        let id = |part: &str| SharedString::from(format!("mention-{}-{part}-{}", kind.name(), group.path));
        // `.mention-source`: the fold chevron, the note's name, its count.
        let source = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                button(id("fold"), pal)
                    .justify_center()
                    .w(px(20.))
                    .h(px(22.))
                    .p(px(2.))
                    .child(icon(if folded { "chevron-right" } else { "chevron-down" }, icons::DEFAULT, pal.muted))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let section = this.section_mut(kind);
                        if !section.folded.remove(&fold_path) {
                            section.folded.insert(fold_path.clone());
                        }
                        cx.notify();
                    })),
            )
            .child(
                button(id("note"), pal)
                    .min_w_0()
                    .text_color(pal.link)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(group.title.clone())
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        this.open(open_path.clone(), first_offset, event.modifiers().platform, cx);
                    })),
            )
            .child(div().text_size(px(12.)).line_height(px(18.)).text_color(pal.muted).child(group.rows.len().to_string()));
        let folder = group.folder.clone().map(|folder| {
            div().ml(px(26.)).mt(px(1.)).text_size(px(11.)).line_height(px(16.5)).text_color(pal.muted).child(folder)
        });
        let blocks = (!folded).then(|| {
            let rows: Vec<AnyElement> = shown
                .iter()
                .enumerate()
                .map(|(position, &row)| self.render_row(kind, group, row, position > 0, mono, cx))
                .collect();
            // `.mention-blocks`: the guide on the left, 8px below the source.
            div().mt(px(8.)).ml(px(9.)).pl(px(2.)).border_l_1().border_color(pal.guide).flex().flex_col().children(rows)
        });
        div().mt(px(20.)).when(first, |this| this.mt(px(20.))).flex().flex_col().child(source).children(folder).children(blocks).into_any_element()
    }

    fn render_row(&self, kind: Kind, group: &Group, index: usize, after: bool, mono: &SharedString, cx: &mut Context<Self>) -> AnyElement {
        let row = &group.rows[index];
        let runs = row.runs.get_or_init(|| preview_runs(&row.excerpt.preview, &row.excerpt.highlights));
        let pal = self.pal;
        let font_size = crate::appearance::settings(cx).font_size;
        let (text, text_runs) = styled_runs(runs, mono, &self.body_font, pal);
        let path = group.path.clone();
        let offset = row.excerpt.from;
        let bounds_path = group.path.clone();
        let rows = self.rows.clone();
        let hover_group = SharedString::from(format!("mention-row-{}-{}-{}", kind.name(), group.path, row.excerpt.block_from));
        let has_context = !row.context.is_empty();
        div()
            .id(SharedString::from(format!("mention-{}-{}-{}", kind.name(), group.path, row.excerpt.block_from)))
            .group(hover_group.clone())
            .relative()
            .w_full()
            .when(after, |this| this.mt(px(3.)))
            .pt(px(6.))
            .pb(px(6.))
            .pl(px(24.))
            .pr(px(10.))
            .rounded(px(4.))
            .border_1()
            .border_color(transparent_black())
            .cursor_pointer()
            // `.mention-block { font-size: var(--note-font-size) }` at the
            // section's line height, 1.5.
            .text_size(px(font_size))
            .line_height(px(font_size * 1.5))
            .hover(move |style| style.bg(pal.row_hover))
            .when(has_context, |this| {
                this.child(div().mb(px(3.)).text_size(px(12.)).line_height(px(18.)).text_color(pal.muted).child(row.context.clone()))
            })
            .child(
                div()
                    .relative()
                    // `.mention-snippet::before`: the dot.
                    .child(div().absolute().top(px(10.)).left(px(-15.)).size(px(5.)).rounded_full().bg(pal.muted))
                    .child(StyledText::new(text).with_runs(text_runs)),
            )
            .child(
                canvas(
                    move |bounds, _, _| {
                        let mut rows = rows.borrow_mut();
                        rows.retain(|(path, at, _)| !(*path == bounds_path && *at == offset));
                        rows.push((bounds_path.clone(), offset, bounds));
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                this.open(path.clone(), offset, event.modifiers().platform, cx);
            }))
            .into_any_element()
    }
}

/// The preview's runs as one string and its text runs. A final line feed
/// adds no line (as at the end of a `pre-wrap` block).
fn styled_runs(runs: &[PreviewRun], mono: &SharedString, body: &SharedString, pal: Pal) -> (SharedString, Vec<TextRun>) {
    let mut text = String::new();
    let mut out = Vec::new();
    let count = runs.len();
    for (index, run) in runs.iter().enumerate() {
        let mut piece = run.text.as_str();
        if index + 1 == count {
            piece = piece.strip_suffix('\n').unwrap_or(piece);
        }
        if piece.is_empty() {
            continue;
        }
        let mut font = gpui_kit::font(if run.code { mono.clone() } else { body.clone() });
        if run.strong {
            font.weight = FontWeight::SEMIBOLD;
        }
        if run.em {
            font.style = FontStyle::Italic;
        }
        // `.mention-match, .mention-match .mention-link { color: var(--mention-match-text) }`.
        let color = if run.mark {
            pal.match_text
        } else if run.link {
            pal.link
        } else {
            pal.text
        };
        let background = if run.mark {
            Some(pal.match_tint)
        } else if run.code {
            Some(pal.code)
        } else {
            None
        };
        out.push(TextRun {
            len: piece.len(),
            font,
            color,
            background_color: background,
            underline: None,
            strikethrough: run.del.then_some(StrikethroughStyle { thickness: px(1.), color: Some(color) }),
        });
        text.push_str(piece);
    }
    if text.is_empty() {
        text.push(' ');
        out.push(TextRun { len: 1, font: gpui_kit::font(body.clone()), color: pal.text, background_color: None, underline: None, strikethrough: None });
    }
    (text.into(), out)
}

impl Render for MentionsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The helpers below read these.
        self.pal = Pal::new(cx);
        self.body_font = crate::editor::theme::body_family(crate::appearance::settings(cx).font_family);
        let pal = self.pal;
        self.rows.borrow_mut().clear();
        let linked = self.render_section(Kind::Linked, window, cx);
        // `UnlinkedMentions` renders nothing until it has a match (or an error).
        let unlinked = (self.unlinked.error.is_some() || self.unlinked.count > 0).then(|| self.render_section(Kind::Unlinked, window, cx));
        div()
            .id("note-mentions")
            .block_mouse_except_scroll()
            .w_full()
            .flex()
            .flex_col()
            // `.linked-mentions { font: 14px/1.5 var(--note-font-family) }`.
            .font_family(self.body_font.clone())
            .text_size(px(14.))
            .line_height(px(21.))
            .text_color(pal.text)
            // Keys the filter lets through end here: the view sits inside
            // the editor, which would act on them too.
            .on_action(|_: &Enter, _, cx| cx.stop_propagation())
            .on_action(|_: &Escape, _, cx| cx.stop_propagation())
            .on_action(|_: &MoveUp, _, cx| cx.stop_propagation())
            .on_action(|_: &MoveDown, _, cx| cx.stop_propagation())
            .on_action(|_: &Backspace, _, cx| cx.stop_propagation())
            .on_action(|_: &Delete, _, cx| cx.stop_propagation())
            // `.linked-mentions` is 684px wide where the editor's text column
            // is 680px (see `NoteProperties`).
            .child(div().mx(px(-2.)).flex().flex_col().child(linked).children(unlinked))
            .child({
                let root = self.root.clone();
                canvas(move |bounds, _, _| root.set(bounds), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
            })
    }
}

/// Feeds the view from the vault index (`crate::index`): the open note's
/// mentions are queried on a background thread when it opens and when the
/// index reports a change that can affect them, one query at a time (a
/// request while one runs runs once after it). Nothing polls.
pub struct MentionsFeed {
    pub view: Entity<MentionsView>,
    service: Entity<crate::index::IndexService>,
    target: Option<String>,
    running: bool,
    pending: bool,
    _changes: Subscription,
}

/// What a background query found for the open note, with the rows built.
struct Found {
    target: String,
    linked: Linked,
    linked_rows: (SortOrder, Vec<Group>),
    unlinked: Vec<Group>,
}

impl MentionsFeed {
    pub fn new<T: 'static>(vault: std::path::PathBuf, window: &mut Window, cx: &mut Context<T>, feed: fn(&mut T) -> &mut MentionsFeed) -> MentionsFeed {
        let service = crate::index::IndexService::of(&vault, cx);
        let changes = cx.subscribe(&service, move |this, _, change: &std::sync::Arc<vault_index::Change>, cx| {
            let me = feed(this);
            // Any note's prose can gain or lose an unlinked mention.
            let relevant = change.initial || change.resolver || !change.changed.is_empty() || !change.removed.is_empty();
            if relevant && me.target.is_some() {
                me.request(cx, feed);
            }
        });
        MentionsFeed { view: cx.new(|cx| MentionsView::new(window, cx)), service, target: None, running: false, pending: false, _changes: changes }
    }

    /// Shows `target`'s mentions (a vault-relative path), refreshing them.
    pub fn open<T: 'static>(&mut self, target: Option<String>, window: &mut Window, cx: &mut Context<T>, feed: fn(&mut T) -> &mut MentionsFeed) {
        if self.target != target {
            self.target = target.clone();
            self.view.update(cx, |view, cx| view.set_target(target, window, cx));
        }
        self.request(cx, feed);
    }

    /// The pane wrote `path` (vault-relative) with `text`: the index takes
    /// it now, and its change event brings the mentions up to date.
    pub fn saved<T: 'static>(&mut self, path: String, text: String, cx: &mut Context<T>, _feed: fn(&mut T) -> &mut MentionsFeed) {
        self.service.read(cx).index.note_saved(&path, &text);
    }

    fn request<T: 'static>(&mut self, cx: &mut Context<T>, feed: fn(&mut T) -> &mut MentionsFeed) {
        if self.running {
            self.pending = true;
            return;
        }
        let Some(target) = self.target.clone() else { return };
        self.running = true;
        let index = self.service.read(cx).index.0.clone();
        let sort = self.view.read(cx).sort;
        let task = cx.background_executor().spawn(async move {
            let started = std::time::Instant::now();
            let linked = crate::reference_index::linked(&index, &target);
            let unlinked = crate::reference_index::unlinked(&index, &target);
            let linked_rows = (sort, build_groups(&linked.groups, Some((&linked.dates, sort))));
            let unlinked = build_groups(&unlinked, None);
            log::debug!("mentions: queried {target} in {:.1} ms", started.elapsed().as_secs_f64() * 1000.);
            Found { target, linked, linked_rows, unlinked }
        });
        cx.spawn(async move |this, cx| {
            let found = task.await;
            let _ = this.update(cx, |this, cx| {
                let me = feed(this);
                me.running = false;
                if me.target.as_deref() == Some(found.target.as_str()) {
                    me.view.update(cx, |view, cx| {
                        view.set_linked(&found.target, found.linked, found.linked_rows, cx);
                        view.set_unlinked(&found.target, found.unlinked, cx);
                    });
                }
                if std::mem::take(&mut me.pending) {
                    me.request(cx, feed);
                }
            });
        })
        .detach();
    }
}
