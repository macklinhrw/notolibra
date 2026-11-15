//! The reader's panels, as `EpubPane.tsx`, `ReaderSettings.tsx` and
//! `HighlightMenus.tsx` draw them (metrics and colours from `epub.css`):
//! the contents/bookmarks/notes drawer over the page, the reader settings
//! popover, and the selection and highlight menus.

use super::colors::{ReaderColors, hsla};
use super::view::swatch_color;
use super::{EpubPane, SidebarTab};
use epub::highlights::HighlightColor;
use epub::package::TocItem;
use epub::preferences::{BookFont, ColumnWidth, Contrast, LineSpacing, PageTheme, ParagraphSpacing, ReaderPreferences, Spread};
use gpui_kit::{prelude::FluentBuilder as _, *};
use ui::StyledExt as _;

pub(super) const FONTS: [(BookFont, &str); 4] =
    [(BookFont::Original, "Original"), (BookFont::Charter, "Charter"), (BookFont::Iowan, "Iowan"), (BookFont::Sans, "Sans")];
pub(super) const THEMES: [(PageTheme, &str); 4] =
    [(PageTheme::App, "Match app"), (PageTheme::Paper, "Paper"), (PageTheme::Sepia, "Sepia"), (PageTheme::Night, "Night")];

fn font_family(font: BookFont) -> &'static str {
    match font {
        BookFont::Original => "Georgia",
        BookFont::Charter => "Charter",
        BookFont::Iowan => "Iowan Old Style",
        BookFont::Sans => ".SystemUIFont",
    }
}

fn paragraph_label(value: ParagraphSpacing) -> String {
    match value {
        ParagraphSpacing::Book => "As published".into(),
        ParagraphSpacing::Lines(v) if v == 0. => "None".into(),
        ParagraphSpacing::Lines(v) if v == 1. => "1 line".into(),
        ParagraphSpacing::Lines(v) => format!("{v} lines"),
    }
}

impl EpubPane {
    /// The `ui` colours inside the reader (its page theme's).
    pub(super) fn ui_colors(&self, cx: &App) -> ::ui::Colors {
        self.colors.ui(*::ui::colors(cx))
    }

    pub(super) fn render_sidebar(&mut self, tab: SidebarTab, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let u = self.ui_colors(cx);
        let cursor = self.drawer_cursor(window);
        let marker = self.panel.reveal.marker(&self.panel.drawer_scroll).into_any_element();
        let mut marker = Some(marker);
        const TABS: [SidebarTab; 3] = [SidebarTab::Contents, SidebarTab::Bookmarks, SidebarTab::Notes];
        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .pt(px(15.))
            .pr(px(12.))
            .pb(px(10.))
            .pl(px(12.))
            .child(
                ::ui::Button::new("epub-sidebar-close")
                    .icon("panel-left-close")
                    .quiet()
                    .tooltip("Hide sidebar")
                    .on_click(cx.listener(|this, _, _, cx| this.set_sidebar(None, cx))),
            )
            .child(
                ::ui::Tabs::new("epub-sidebar-tabs")
                    .variant(::ui::TabsVariant::Pill)
                    .tabs(["Contents", "Bookmarks", "Notes"])
                    .selected(TABS.iter().position(|t| *t == tab).unwrap_or(0))
                    .flex_1()
                    .min_w_0()
                    .on_change(cx.listener(|this, index: &usize, _, cx| this.set_sidebar(Some(TABS[*index]), cx))),
            );
        let empty = |text: &'static str| div().px(px(10.)).text_style(::ui::Type::Body).text_color(u.muted_foreground).child(text);
        let note_button = |id: &'static str, label: &'static str, path: String, cx: &mut Context<Self>| {
            ::ui::Button::new(id)
                .label(label)
                .icon("notebook-text")
                .ghost()
                .w_full()
                .justify_start()
                .mt(px(8.))
                .on_click(cx.listener(move |this, _, _, cx| this.show_in_note(path.clone(), None, cx)))
        };
        // A passage in a list: its chapter over its text; the action shows on
        // hover, and with the keyboard's cursor on it.
        let passage = |id: ElementId,
                       chapter: String,
                       body: AnyElement,
                       action: AnyElement,
                       go: Box<dyn Fn(&mut EpubPane, &mut Context<EpubPane>)>,
                       mark: Option<AnyElement>,
                       cx: &mut Context<Self>| {
            let group = SharedString::from(format!("{id:?}-row"));
            let ringed = mark.is_some();
            div()
                .id(id)
                .relative()
                .when(ringed, |this| this.bg(u.list_hover))
                .children(mark)
                .group(group.clone())
                .flex()
                .items_start()
                .gap(px(2.))
                .px(px(10.))
                .py(px(8.))
                .rounded(::ui::radius::MD)
                .text_style(::ui::Type::Body)
                .cursor_pointer()
                .hover(move |s| s.bg(u.list_hover))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_style(::ui::Type::Caption)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(u.muted_foreground)
                                .child(chapter),
                        )
                        .child(body),
                )
                .child(div().when(!ringed, |this| this.invisible()).group_hover(group, |s| s.visible()).child(action))
                .on_click(cx.listener(move |this, _, _, cx| go(this, cx)))
                .into_any_element()
        };
        let list: AnyElement = match tab {
            SidebarTab::Contents => {
                let toc = self.opened.as_ref().map(|o| o.toc.clone()).unwrap_or_default();
                let current = self.current().map(|s| s.info.chapter.clone()).unwrap_or_default();
                if toc.is_empty() {
                    empty(if self.opened.is_some() { "This book has no table of contents." } else { "Loading chapters…" })
                        .into_any_element()
                } else {
                    let mut items = Vec::new();
                    self.toc_rows(&toc, 0, &current, cursor, &mut marker, &mut items, cx);
                    div().flex().flex_col().gap(px(1.)).children(items).into_any_element()
                }
            }
            SidebarTab::Bookmarks => {
                let bookmarks = self.bookmarks();
                let note = self.bookmark_note();
                let mut rows = Vec::new();
                for (index, item) in bookmarks.iter().enumerate() {
                    let (target, removed) = (item.cfi.clone(), item.clone());
                    let remove =
                        ::ui::Button::new(("epub-bookmark-remove", index)).icon("x").quiet().small().tooltip("Remove bookmark").on_click(
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.remove_bookmark(&removed, cx)
                            }),
                        );
                    rows.push(passage(
                        ("epub-bookmark-row", index).into(),
                        if item.chapter.is_empty() { "Bookmark".to_owned() } else { item.chapter.clone() },
                        div().child(if item.text.is_empty() { "Bookmarked page".to_owned() } else { item.text.clone() }).into_any_element(),
                        remove.into_any_element(),
                        Box::new(move |this, cx| {
                            this.go_to(epub_engine::Target::Cfi(target.clone()), cx);
                            this.set_sidebar(None, cx);
                        }),
                        if cursor == Some(index) { marker.take() } else { None },
                        cx,
                    ));
                }
                div()
                    .flex()
                    .flex_col()
                    .when(bookmarks.is_empty(), |this| {
                        this.child(empty("No bookmarks yet. Use the bookmark button at the top right to mark the page you are on."))
                    })
                    .children(rows)
                    .when_some(note, |this, path| this.child(note_button("epub-open-bookmarks-note", "Open bookmarks note", path, cx)))
                    .into_any_element()
            }
            SidebarTab::Notes => {
                let highlights = self.listed_highlights();
                let comments = self.comments();
                let note = self.book_note();
                let mut rows = Vec::new();
                for (index, item) in highlights.iter().enumerate() {
                    let target = item.cfi.clone();
                    let (path, position) = (item.note_path.clone(), item.position);
                    let comment = comments.get(&item.cfi).cloned();
                    let open = ::ui::Button::new(("epub-note-open", index))
                        .icon("notebook-text")
                        .quiet()
                        .small()
                        .tooltip("Show in note")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.show_in_note(path.clone(), Some(position), cx)
                        }));
                    let body = div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .pl(px(9.))
                                .border_l(px(3.))
                                .border_color(swatch_color(item.color))
                                .line_clamp(4)
                                .child(if item.text.is_empty() { "Highlighted passage".to_owned() } else { item.text.clone() }),
                        )
                        .when_some(comment, |this, comment| {
                            this.child(div().mt(px(2.)).pl(px(12.)).text_color(u.muted_foreground).line_clamp(3).child(comment))
                        });
                    rows.push(passage(
                        ("epub-note-row", index).into(),
                        if item.chapter.is_empty() { "Highlight".to_owned() } else { item.chapter.clone() },
                        body.into_any_element(),
                        open.into_any_element(),
                        Box::new(move |this, cx| {
                            this.go_to(epub_engine::Target::Cfi(target.clone()), cx);
                            this.set_sidebar(None, cx);
                        }),
                        if cursor == Some(index) { marker.take() } else { None },
                        cx,
                    ));
                }
                div()
                    .flex()
                    .flex_col()
                    .when(highlights.is_empty(), |this| {
                        this.child(empty("No highlights yet. Select text on the page to highlight it and add a note."))
                    })
                    .children(rows)
                    .when_some(note, |this, path| this.child(note_button("epub-open-book-note", "Open highlights note", path, cx)))
                    .into_any_element()
            }
        };
        div()
            .id("epub-sidebar")
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .w(px(300.))
            .max_w(relative(0.85))
            .flex()
            .flex_col()
            .bg(u.surface)
            .border_r_1()
            .border_color(u.border)
            .elevation(::ui::Elevation::Lg)
            .font_ui()
            .text_color(u.foreground)
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(
                div()
                    .id("epub-sidebar-list")
                    .track_scroll(&self.panel.drawer_scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(12.))
                    .pb(px(12.))
                    .child(list),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn toc_rows(
        &self,
        items: &[TocItem],
        depth: usize,
        current: &str,
        cursor: Option<usize>,
        marker: &mut Option<AnyElement>,
        out: &mut Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) {
        for item in items {
            let index = out.len();
            let active = !item.label.is_empty() && item.label == current;
            let href = item.href.clone();
            let ringed = cursor == Some(index);
            let row = ::ui::ListItem::new(
                ("epub-toc", index),
                if item.label.is_empty() { "Untitled chapter".to_owned() } else { item.label.clone() },
            )
            .indent(depth)
            .selected(active)
            .when(ringed, |row| row.force_state(Some(::ui::Interaction::FocusVisible)))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(href) = href.clone() {
                    this.go_to(epub_engine::Target::Href(href), cx);
                }
                this.set_sidebar(None, cx);
            }));
            let mark = if ringed { marker.take() } else { None };
            out.push(match mark {
                Some(mark) => div().relative().child(row).child(mark).into_any_element(),
                None => row.into_any_element(),
            });
            self.toc_rows(&item.subitems, depth + 1, current, cursor, marker, out, cx);
        }
    }

    pub(super) fn render_settings(&mut self, narrow: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        use super::panel_keys::Setting;
        let c = self.colors;
        let u = self.ui_colors(cx);
        let cursor = self.setting_cursor(window);
        let p = self.prefs;
        let fixed = self.fixed();
        let changed = p != ReaderPreferences::default();
        let palette = crate::appearance::colors(cx).palette().clone();
        let row = |label: &'static str, control: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(div().text_style(::ui::Type::Small).text_color(u.muted_foreground).child(label))
                .child(control)
        };
        type Change = Box<dyn Fn(&mut ReaderPreferences)>;
        let stepper = |id: &'static str, value: String, less: Option<Change>, more: Option<Change>, cx: &mut Context<Self>| {
            ::ui::Stepper::new(id, value)
                .when_some(less, |s, less| s.on_decrement(cx.listener(move |this, _, _, cx| this.change_preferences(|p| less(p), cx))))
                .when_some(more, |s, more| s.on_increment(cx.listener(move |this, _, _, cx| this.change_preferences(|p| more(p), cx))))
        };
        // One of a few values, as a segmented control.
        let choices = |id: &'static str,
                       options: Vec<::ui::Segment>,
                       selected: usize,
                       set: Box<dyn Fn(usize, &mut ReaderPreferences)>,
                       cx: &mut Context<Self>| {
            let set = std::rc::Rc::new(set);
            ::ui::Segmented::new(id).segments(options).selected(selected).full_width().on_change(cx.listener(
                move |this, index: &usize, _, cx| {
                    let (set, index) = (set.clone(), *index);
                    this.change_preferences(move |p| set(index, p), cx)
                },
            ))
        };
        let switch_row = |id: &'static str,
                          icon: &'static str,
                          title: &'static str,
                          detail: &'static str,
                          on: bool,
                          toggle: fn(&mut ReaderPreferences),
                          cx: &mut Context<Self>| {
            div().flex().items_start().gap(px(10.)).child(div().mt(px(2.)).child(::ui::Icon::new(icon).color(u.muted_foreground))).child(
                ::ui::Switch::new(id)
                    .label(title)
                    .description(detail)
                    .checked(on)
                    .trailing()
                    .flex_1()
                    .on_change(cx.listener(move |this, _: &bool, _, cx| this.change_preferences(toggle, cx))),
            )
        };
        let size = p.size;
        let text_size = stepper(
            "epub-size",
            format!("{size}px"),
            (!fixed && size > epub::preferences::MIN_SIZE).then(|| Box::new(|p: &mut ReaderPreferences| p.size -= 1) as Change),
            (!fixed && size < epub::preferences::MAX_SIZE).then(|| Box::new(|p: &mut ReaderPreferences| p.size += 1) as Change),
            cx,
        )
        .ends(div().font_family("Charter").text_size(px(13.)).child("A"), div().font_family("Charter").text_size(px(19.)).child("A"));
        let themes = div().flex().gap(px(6.)).children(THEMES.iter().map(|&(theme, label)| {
            let colors = ReaderColors::new(theme, &palette);
            let ink =
                if theme == PageTheme::App { palette.get(note_model::palette::Var::NoteText).unwrap_or(colors.text) } else { colors.text };
            let page = div()
                .size(px(38.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(hsla(colors.bg))
                .border_1()
                .border_color(hsla(super::colors::mix_oklab(ink, 0.22, colors.bg)))
                .text_color(hsla(ink))
                .font_family("Charter")
                .text_size(px(14.))
                .child("Aa");
            ::ui::ChoiceTile::new(SharedString::from(format!("epub-theme-{label}")), label)
                .preview(page)
                .selected(p.theme == theme)
                .on_click(cx.listener(move |this, _, _, cx| this.change_preferences(|p| p.theme = theme, cx)))
        }));
        let fonts = div().flex().gap(px(6.)).children(FONTS.iter().map(|&(font, label)| {
            let sample = div()
                .text_size(px(22.))
                .line_height(relative(1.2))
                .text_color(hsla(c.text))
                .font_family(font_family(font))
                .when(font == BookFont::Original, |this| this.italic())
                .child("Aa");
            ::ui::ChoiceTile::new(SharedString::from(format!("epub-font-{label}")), label)
                .preview(sample)
                .selected(p.font == font)
                .on_click(cx.listener(move |this, _, _, cx| this.change_preferences(|p| p.font = font, cx)))
        }));
        let mut panel = div()
            .id("epub-settings")
            .absolute()
            .top(px(54.))
            .when(narrow, |this| this.left(px(10.)).right(px(10.)))
            .when(!narrow, |this| this.right(px(12.)).w(px(324.)))
            .max_h(px((f32::from(self.reading_bounds.get().size.height) - 66.).max(120.)))
            .overflow_y_scroll()
            .track_scroll(&self.panel.settings_scroll)
            .flex()
            .flex_col()
            .gap(px(16.))
            .pt(px(14.))
            .px(px(14.))
            .pb(px(16.))
            .border_1()
            .border_color(u.border)
            .rounded(::ui::radius::XL)
            .bg(u.surface)
            .elevation(::ui::Elevation::Lg)
            .font_ui()
            .text_style(::ui::Type::Body)
            .text_color(u.foreground)
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_style(::ui::Type::Large).font_weight(FontWeight::SEMIBOLD).child("Reader settings"))
                    .child(
                        ::ui::Button::new("epub-reset")
                            .label("Reset")
                            .icon("rotate-ccw")
                            .ghost()
                            .small()
                            .disabled(!changed)
                            .when(cursor == Some(Setting::Reset), |b| b.force_state(Some(::ui::Interaction::FocusVisible)))
                            .on_click(cx.listener(|this, _, _, cx| this.reset_preferences(cx))),
                    ),
            )
            .when(fixed, |this| {
                this.child(
                    div().text_color(u.muted_foreground).child("This book has a fixed page layout, so only the page colour applies."),
                )
            })
            .child(self.setting_mark(Setting::Size, cursor, row("Text size", text_size.into_any_element()), &u))
            .child(self.setting_mark(Setting::Theme, cursor, row("Page", themes.into_any_element()), &u));
        if !fixed {
            let bionic = switch_row(
                "epub-bionic",
                "bold",
                "Emphasise word beginnings",
                "Bold the opening letters of each word in Latin, Cyrillic and Greek text",
                p.bionic,
                |p| p.bionic = !p.bionic,
                cx,
            );
            panel = panel
                .child(self.setting_mark(Setting::Font, cursor, row("Font", fonts.into_any_element()), &u))
                .child(self.setting_mark(Setting::Bionic, cursor, bionic, &u));
            if p.bionic {
                use epub::bionic::Strength;
                const STRENGTHS: [Strength; 3] = [Strength::Light, Strength::Medium, Strength::Strong];
                let at = STRENGTHS.iter().position(|s| *s == p.bionic_strength).unwrap_or(1);
                let strength = choices(
                    "epub-strength",
                    vec!["Light".into(), "Medium".into(), "Strong".into()],
                    at,
                    Box::new(|i, p| p.bionic_strength = STRENGTHS[i]),
                    cx,
                );
                panel = panel.child(self.setting_mark(Setting::Strength, cursor, strength, &u));
            }
            let more = self.more_open;
            let disclosure =
                ::ui::Disclosure::new("epub-more", "More options").open(more).on_toggle(cx.listener(|this, open: &bool, _, cx| {
                    this.more_open = *open;
                    cx.notify();
                }));
            panel = panel.child(div().pt(px(8.)).border_t_1().border_color(u.border).child(self.setting_mark(
                Setting::More,
                cursor,
                disclosure,
                &u,
            )));
            if more {
                const SPREADS: [Spread; 2] = [Spread::Auto, Spread::Single];
                const WIDTHS: [ColumnWidth; 3] = [ColumnWidth::Narrow, ColumnWidth::Medium, ColumnWidth::Wide];
                const LINES: [LineSpacing; 3] = [LineSpacing::Tight, LineSpacing::Normal, LineSpacing::Loose];
                let layout = choices(
                    "epub-spread",
                    vec![::ui::Segment::new("Two pages").icon("columns-2"), ::ui::Segment::new("Single page").icon("square")],
                    SPREADS.iter().position(|v| *v == p.spread).unwrap_or(0),
                    Box::new(|i, p| p.spread = SPREADS[i]),
                    cx,
                );
                let widths = choices(
                    "epub-width",
                    vec!["Narrow".into(), "Medium".into(), "Wide".into()],
                    WIDTHS.iter().position(|v| *v == p.width).unwrap_or(1),
                    Box::new(|i, p| p.width = WIDTHS[i]),
                    cx,
                );
                let spacing = choices(
                    "epub-line",
                    vec!["Tight".into(), "Normal".into(), "Loose".into()],
                    LINES.iter().position(|v| *v == p.line_spacing).unwrap_or(1),
                    Box::new(|i, p| p.line_spacing = LINES[i]),
                    cx,
                );
                let spacings = epub::preferences::PARAGRAPH_SPACINGS;
                let index = spacings.iter().position(|s| *s == p.paragraphs).unwrap_or(0);
                let paragraphs = stepper(
                    "epub-paragraphs",
                    paragraph_label(p.paragraphs),
                    (index > 0).then(|| Box::new(move |p: &mut ReaderPreferences| p.paragraphs = spacings[index - 1]) as Change),
                    (index + 1 < spacings.len())
                        .then(|| Box::new(move |p: &mut ReaderPreferences| p.paragraphs = spacings[index + 1]) as Change),
                    cx,
                );
                let contrasts = [Contrast::Soft, Contrast::Normal, Contrast::Crisp];
                let at = contrasts.iter().position(|v| *v == p.contrast).unwrap_or(1);
                let contrast = stepper(
                    "epub-contrast",
                    ["Soft", "Normal", "Crisp"][at].to_owned(),
                    (at > 0).then(|| Box::new(move |p: &mut ReaderPreferences| p.contrast = contrasts[at - 1]) as Change),
                    (at + 1 < 3).then(|| Box::new(move |p: &mut ReaderPreferences| p.contrast = contrasts[at + 1]) as Change),
                    cx,
                );
                panel = panel.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(16.))
                        .child(self.setting_mark(Setting::Spread, cursor, row("Layout", layout.into_any_element()), &u))
                        .child(self.setting_mark(Setting::Width, cursor, row("Column width", widths.into_any_element()), &u))
                        .child(self.setting_mark(Setting::Lines, cursor, row("Line spacing", spacing.into_any_element()), &u))
                        .child(self.setting_mark(
                            Setting::Paragraphs,
                            cursor,
                            row("Space between paragraphs", paragraphs.into_any_element()),
                            &u,
                        ))
                        .child(self.setting_mark(Setting::Contrast, cursor, row("Text contrast", contrast.into_any_element()), &u))
                        .child(self.setting_mark(
                            Setting::Justify,
                            cursor,
                            switch_row(
                                "epub-justify",
                                "text-align-justify",
                                "Justify text",
                                "Even right edge with hyphenation, like a printed book",
                                p.justify,
                                |p| p.justify = !p.justify,
                                cx,
                            ),
                            &u,
                        )),
                );
            }
        }
        panel.into_any_element()
    }

    /// The selection menu, or the highlight editor.
    pub(super) fn render_menus(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let u = self.ui_colors(cx);
        let container = self.reading_bounds.get();
        let place = |anchor: Bounds<Pixels>, width: f32, height: f32| {
            // Above the passage, or below it near the top; inside the reader.
            let (gap, margin) = (10., 8.);
            let center = f32::from(anchor.center().x - container.left());
            let left = (center - width / 2.).clamp(margin, (f32::from(container.size.width) - width - margin).max(margin));
            let above = f32::from(anchor.top() - container.top()) - gap - height;
            let top = if above >= margin {
                above
            } else {
                (f32::from(container.size.height) - height - margin).min(f32::from(anchor.bottom() - container.top()) + gap)
            };
            (px(left), px(top.max(margin)))
        };
        let swatches = |value: Option<HighlightColor>, editor: bool, cx: &mut Context<Self>| {
            div().flex().gap(px(2.)).children(HighlightColor::ALL.iter().map(|&color| {
                ::ui::Swatch::new(
                    SharedString::from(format!("epub-swatch-{}{}", color.id(), if editor { "-edit" } else { "" })),
                    swatch_color(color),
                )
                .tooltip(color.label())
                .selected(value == Some(color))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if editor {
                        this.recolor(color, cx);
                    } else {
                        let anchor = this.selection.as_ref().and_then(|s| this.anchor_of(&s.rects));
                        this.highlight_selection(color, false, anchor, cx);
                    }
                }))
            }))
        };
        // A floating bar over the page; presses stay in it.
        let frame = |id: &'static str| {
            div()
                .id(id)
                .absolute()
                .flex()
                .items_center()
                .gap(px(2.))
                .p(px(4.))
                .border_1()
                .border_color(u.border)
                .rounded(::ui::radius::XL)
                .bg(u.surface)
                .text_color(u.foreground)
                .font_ui()
                .text_style(::ui::Type::Body)
                .elevation(::ui::Elevation::Lg)
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };
        if let Some(selection) = self.selection.clone().filter(|s| !s.dragging && !self.fixed()) {
            let anchor = self.anchor_of(&selection.rects)?;
            let (left, top) = place(anchor, 280., 40.);
            let last = self.last_color;
            return Some(
                frame("epub-selection-menu")
                    .left(left)
                    .top(top)
                    .child(swatches(Some(last), false, cx))
                    .child(::ui::vertical_separator(cx).mx(px(4.)))
                    .child(::ui::Button::new("epub-selection-note").label("Note").icon("notebook-pen").ghost().on_click(cx.listener(
                        move |this, _, _, cx| {
                            let anchor = this.selection.as_ref().and_then(|s| this.anchor_of(&s.rects));
                            this.highlight_selection(last, true, anchor, cx);
                        },
                    )))
                    .child(
                        ::ui::Button::new("epub-selection-copy")
                            .icon("copy")
                            .quiet()
                            .tooltip("Copy quote with link")
                            .on_click(cx.listener(|this, _, _, cx| this.copy_quote(cx))),
                    )
                    // Read aloud from the selection's start, on through the book.
                    .child(::ui::Button::new("epub-selection-read").icon("audio-lines").quiet().tooltip("Read aloud from here").on_click(
                        cx.listener(|this, _, _, cx| {
                            let from = this.selection.as_ref().map(|s| s.cfi.clone());
                            this.read_aloud(from, cx);
                        }),
                    ))
                    // Add to chat (⌘L): the selection as a chip in the current chat.
                    .child(
                        ::ui::Button::new("epub-selection-chat")
                            .icon("message-square-plus")
                            .quiet()
                            .tooltip(format!("{} (⌘L)", crate::host::add_to_chat_label(cx)))
                            .on_click(cx.listener(|this, _, window, cx| this.add_selection_to_chat(window, cx))),
                    )
                    .into_any_element(),
            );
        }
        let editing = self.editing.clone()?;
        let (color, comment, recorded) = self.edited()?;
        let editable = comment.is_some();
        let (left, top) = place(editing.anchor, 300., if editable { 108. } else { 44. });
        if editable && self.comment.is_none() {
            let initial = comment.clone().unwrap_or_default();
            let field =
                cx.new(|cx| gpui_kit::component::input::TextareaState::new(window, cx).placeholder("Add a note…").default_value(initial));
            let subscription = cx.subscribe(&field, |this, _, event: &gpui_kit::component::input::InputEvent, cx| {
                if matches!(event, gpui_kit::component::input::InputEvent::Change) {
                    this.comment_changed(cx);
                }
            });
            self._subscriptions.push(subscription);
            if editing.focus {
                field.update(cx, |field, cx| field.focus(window, cx));
            }
            self.comment = Some(field);
        }
        let source = recorded.as_ref().map(|r| r.note_title.clone()).unwrap_or_default();
        let (target, at) = if editable {
            let book = self.book_note();
            let at = self.notes.highlights.iter().find(|h| h.cfi == editing.cfi && Some(&h.note_path) == book.as_ref()).map(|h| h.position);
            (book, at)
        } else {
            (recorded.as_ref().map(|r| r.note_path.clone()), recorded.as_ref().map(|r| r.position))
        };
        let bar = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .min_w_0()
            .when(editable, |this| this.child(swatches(Some(color), true, cx)))
            .when(!editable, |this| {
                this.child(
                    div()
                        .min_w_0()
                        .px(px(6.))
                        .truncate()
                        .text_style(::ui::Type::Small)
                        .text_color(u.muted_foreground)
                        .child(format!("From {source}")),
                )
            })
            .child(div().flex_1())
            .child({
                let from = editing.cfi.clone();
                ::ui::Button::new("epub-highlight-read").icon("audio-lines").quiet().tooltip("Read aloud from here").on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.close_editor(cx);
                        this.read_aloud(Some(from.clone()), cx);
                    },
                ))
            })
            .child(
                ::ui::Button::new("epub-highlight-open")
                    .icon("notebook-text")
                    .quiet()
                    .tooltip(if editable { "Show in book note" } else { "Open the note" })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.close_editor(cx);
                        if let Some(target) = target.clone() {
                            this.show_in_note(target, at, cx);
                        }
                    })),
            )
            .when(editable, |this| {
                this.child(
                    ::ui::Button::new("epub-highlight-remove")
                        .icon("trash")
                        .quiet()
                        .tooltip("Remove highlight")
                        .on_click(cx.listener(|this, _, _, cx| this.remove_highlight(cx))),
                )
            });
        let mut panel =
            frame("epub-highlight-editor").left(left).top(top).w(px(300.)).flex_col().items_stretch().gap(px(6.)).p(px(6.)).child(bar);
        if let Some(field) = &self.comment {
            panel = panel.child(::ui::TextArea::new(field).height(px(58.)));
        }
        Some(panel.into_any_element())
    }
}
