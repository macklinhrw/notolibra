//! The in-note search panel (`SearchPanel` in `@codemirror/search`, at the
//! editor's bottom as `.cm-panels-bottom`): find and replace fields, next,
//! previous and all, the match case / regexp / by word options, replace and
//! replace all, and ×. The editor owns the query and runs the commands.

use ::ui::{InputEscape, InputEvent, InputState};
use editor_core::search::SearchQuery;
use gpui_kit::*;
use ui::StyledExt as _;

/// What the panel asks the editor to do.
pub enum SearchPanelEvent {
    /// The fields changed (`commit`).
    Query(SearchQuery),
    Next,
    Previous,
    SelectAll,
    ReplaceNext,
    ReplaceAll,
    Close,
}

impl EventEmitter<SearchPanelEvent> for SearchPanel {}

pub struct SearchPanel {
    search: Entity<InputState>,
    replace: Entity<InputState>,
    query: SearchQuery,
    _subscriptions: Vec<Subscription>,
}

impl SearchPanel {
    pub fn new(query: SearchQuery, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("Find");
            state.set_value(query.search.clone(), window, cx);
            state
        });
        let replace = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("Replace");
            state.set_value(query.replace.clone(), window, cx);
            state
        });
        let subscriptions = vec![
            cx.subscribe_in(&search, window, |this, _, event: &InputEvent, _, cx| match event {
                InputEvent::Change => this.commit(cx),
                // Enter finds the next match; Shift-Enter the previous one.
                InputEvent::PressEnter { shift, .. } => cx.emit(if *shift { SearchPanelEvent::Previous } else { SearchPanelEvent::Next }),
                _ => {}
            }),
            cx.subscribe_in(&replace, window, |this, _, event: &InputEvent, _, cx| match event {
                InputEvent::Change => this.commit(cx),
                InputEvent::PressEnter { .. } => cx.emit(SearchPanelEvent::ReplaceNext),
                _ => {}
            }),
        ];
        SearchPanel { search, replace, query, _subscriptions: subscriptions }
    }

    /// Focuses the find field with its text selected (`mount`, and Mod-f
    /// while open).
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |state, cx| {
            state.focus(window, cx);
            state.select_all(window, cx);
        });
    }

    /// Shows a query the editor set (`setQuery`).
    pub fn set_query(&mut self, query: SearchQuery, window: &mut Window, cx: &mut Context<Self>) {
        if query == self.query {
            return;
        }
        self.search.update(cx, |state, cx| state.set_value(query.search.clone(), window, cx));
        self.replace.update(cx, |state, cx| state.set_value(query.replace.clone(), window, cx));
        self.query = query;
        cx.notify();
    }

    pub fn query(&self) -> &SearchQuery {
        &self.query
    }

    pub fn contains_focus(&self, window: &Window, cx: &App) -> bool {
        self.search.read(cx).focus_handle(cx).contains_focused(window, cx)
            || self.replace.read(cx).focus_handle(cx).contains_focused(window, cx)
    }

    /// `commit`: the fields as a query, sent when it changed.
    fn commit(&mut self, cx: &mut Context<Self>) {
        let query = SearchQuery {
            search: self.search.read(cx).value().to_string(),
            replace: self.replace.read(cx).value().to_string(),
            ..self.query.clone()
        };
        if query != self.query {
            self.query = query.clone();
            cx.emit(SearchPanelEvent::Query(query));
        }
    }

    fn toggle(&mut self, option: fn(&mut SearchQuery) -> &mut bool, cx: &mut Context<Self>) {
        let mut query = self.query.clone();
        let flag = option(&mut query);
        *flag = !*flag;
        self.query = query.clone();
        cx.emit(SearchPanelEvent::Query(query));
        cx.notify();
    }
}

impl Render for SearchPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = ::ui::colors(cx);
        let entity = cx.entity();
        let send = |id: &'static str, event: fn() -> SearchPanelEvent| {
            let entity = entity.clone();
            ::ui::Button::new(id).on_click(move |_, _, cx| entity.update(cx, |_, cx| cx.emit(event())))
        };
        // Match case, regexp and whole word, as toggles inside the find field.
        let option = |id: &'static str, glyph: &'static str, tip: &'static str, on: bool, field: fn(&mut SearchQuery) -> &mut bool| {
            let entity = entity.clone();
            ::ui::Button::new(id)
                .label(glyph)
                .quiet()
                .xsmall()
                .selected(on)
                .tab_stop(false)
                .tooltip(tip)
                .on_click(move |_, _, cx| entity.update(cx, |panel, cx| panel.toggle(field, cx)))
        };
        let options = div()
            .flex()
            .gap(px(1.))
            .child(option("search-case", "Aa", "Match case", self.query.case_sensitive, |q| &mut q.case_sensitive))
            .child(option("search-word", "ab", "Whole word", self.query.whole_word, |q| &mut q.whole_word))
            .child(option("search-re", ".*", "Regular expression", self.query.regexp, |q| &mut q.regexp));
        let row = || div().flex().items_center().gap(px(4.));
        div()
            .id("search-panel")
            .key_context("SearchPanel")
            .occlude()
            // Escape closes the panel from a field: the input's own Escape
            // action propagates once it has nothing to dismiss.
            .on_action(cx.listener(|_, _: &InputEscape, _, cx| cx.emit(SearchPanelEvent::Close)))
            .relative()
            .w_full()
            // `.cm-panels`: the pane surface, a top border.
            .bg(c.surface)
            .text_color(c.muted_foreground)
            .border_t_1()
            .border_color(c.border)
            .px(px(6.))
            .pt(px(4.))
            .pb(px(6.))
            .font_ui()
            .text_style(::ui::Type::Small)
            .child(
                row()
                    .child(::ui::TextField::new(&self.search).leading_icon("search").trailing(options).small().w(px(300.)))
                    .child(
                        send("search-prev", || SearchPanelEvent::Previous)
                            .icon("arrow-up")
                            .quiet()
                            .small()
                            .tooltip_with(::ui::Tip::new("Previous match").shortcut("⇧↵")),
                    )
                    .child(
                        send("search-next", || SearchPanelEvent::Next)
                            .icon("arrow-down")
                            .quiet()
                            .small()
                            .tooltip_with(::ui::Tip::new("Next match").shortcut("↵")),
                    )
                    .child(send("search-all", || SearchPanelEvent::SelectAll).label("Select all").ghost().small())
                    .child(div().flex_1())
                    .child(
                        send("search-close", || SearchPanelEvent::Close)
                            .icon("x")
                            .quiet()
                            .small()
                            .tooltip_with(::ui::Tip::new("Close").shortcut("Esc")),
                    ),
            )
            .child(
                row()
                    .mt(px(4.))
                    .child(::ui::TextField::new(&self.replace).leading_icon("replace").small().w(px(300.)))
                    .child(send("search-replace", || SearchPanelEvent::ReplaceNext).label("Replace").outline().small())
                    .child(send("search-replace-all", || SearchPanelEvent::ReplaceAll).label("Replace all").outline().small()),
            )
    }
}
