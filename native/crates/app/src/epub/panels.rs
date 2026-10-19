//! The reader's panels, as `EpubPane.tsx`, `ReaderSettings.tsx` and
//! `HighlightMenus.tsx` draw them (metrics and colours from `epub.css`):
//! the contents/bookmarks/notes drawer over the page, the reader settings
//! popover, and the selection and highlight menus.

use super::colors::{ReaderColors, hsla};
use super::view::swatch_color;
use super::{EpubPane, SidebarTab};
use crate::icons;
use epub::highlights::HighlightColor;
use epub::package::TocItem;
use epub::preferences::{BookFont, ColumnWidth, Contrast, LineSpacing, PageTheme, ParagraphSpacing, ReaderPreferences, Spread};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{prelude::FluentBuilder as _, *};

const FONTS: [(BookFont, &str); 4] = [(BookFont::Original, "Original"), (BookFont::Charter, "Charter"), (BookFont::Iowan, "Iowan"), (BookFont::Sans, "Sans")];
const THEMES: [(PageTheme, &str); 4] = [(PageTheme::App, "Match app"), (PageTheme::Paper, "Paper"), (PageTheme::Sepia, "Sepia"), (PageTheme::Night, "Night")];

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
    pub(super) fn render_sidebar(&mut self, tab: SidebarTab, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let c = self.colors;
        let tab_button = |id: &'static str, label: &'static str, which: SidebarTab| {
            let active = tab == which;
            div()
                .id(id)
                .flex_1()
                .min_w_0()
                .h(px(26.))
                .px(px(10.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_color(hsla(if active { c.text } else { c.muted }))
                .when(active, |this| this.bg(hsla(c.raised)).shadow_sm())
                .cursor_pointer()
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| this.set_sidebar(Some(which), cx)))
        };
        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .pt(px(15.))
            .pr(px(12.))
            .pb(px(10.))
            .pl(px(17.))
            .child(
                div()
                    .id("epub-sidebar-close")
                    .size(px(32.))
                    .flex_none()
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(hsla(c.line)))
                    .tooltip(|window, cx| Tooltip::new("Hide sidebar").build(window, cx))
                    .child(icons::icon("panel-left-close", 17., hsla(c.muted)))
                    .on_click(cx.listener(|this, _, _, cx| this.set_sidebar(None, cx))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .gap(px(2.))
                    .p(px(3.))
                    .rounded_full()
                    .bg(hsla(c.fill))
                    .child(tab_button("epub-tab-contents", "Contents", SidebarTab::Contents))
                    .child(tab_button("epub-tab-bookmarks", "Bookmarks", SidebarTab::Bookmarks))
                    .child(tab_button("epub-tab-notes", "Notes", SidebarTab::Notes)),
            );
        let empty = |text: &'static str| div().px(px(10.)).text_size(px(13.)).line_height(relative(1.6)).text_color(hsla(c.ui_muted)).child(text);
        let note_button = |id: &'static str, label: &'static str, path: String| {
            div()
                .id(id)
                .mt(px(8.))
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(10.))
                .py(px(8.))
                .rounded(px(6.))
                .text_size(px(13.))
                .text_color(hsla(c.ui_muted))
                .cursor_pointer()
                .hover(|s| s.bg(hsla(c.hover)))
                .child(icons::icon("notebook-text", 16., hsla(c.ui_muted)))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| this.show_in_note(path.clone(), None, cx)))
        };
        let list: AnyElement = match tab {
            SidebarTab::Contents => {
                let toc = self.opened.as_ref().map(|o| o.toc.clone()).unwrap_or_default();
                let current = self.current().map(|s| s.info.chapter.clone()).unwrap_or_default();
                if toc.is_empty() {
                    empty(if self.opened.is_some() { "This book has no table of contents." } else { "Loading chapters…" }).into_any_element()
                } else {
                    let mut items = Vec::new();
                    self.toc_rows(&toc, 0, &current, &mut items, cx);
                    div().flex().flex_col().children(items).into_any_element()
                }
            }
            SidebarTab::Bookmarks => {
                let bookmarks = self.bookmarks();
                let note = self.bookmark_note();
                div()
                    .flex()
                    .flex_col()
                    .when(bookmarks.is_empty(), |this| this.child(empty("No bookmarks yet. Use the bookmark button at the top right to mark the page you are on.")))
                    .children(bookmarks.into_iter().enumerate().map(|(index, item)| {
                        let target = item.cfi.clone();
                        let removed = item.clone();
                        div()
                            .id(("epub-bookmark-row", index))
                            .group("epub-row")
                            .flex()
                            .items_start()
                            .gap(px(2.))
                            .child(
                                div()
                                    .id(("epub-bookmark-go", index))
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .px(px(10.))
                                    .py(px(8.))
                                    .rounded(px(6.))
                                    .text_size(px(13.))
                                    .line_height(relative(1.5))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(hsla(c.hover)))
                                    .child(div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(hsla(c.ui_muted)).child(if item.chapter.is_empty() { "Bookmark".to_owned() } else { item.chapter.clone() }))
                                    .child(if item.text.is_empty() { "Bookmarked page".to_owned() } else { item.text.clone() })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.go_to(epub_engine::Target::Cfi(target.clone()), cx);
                                        this.set_sidebar(None, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .id(("epub-bookmark-remove", index))
                                    .mt(px(4.))
                                    .p(px(6.))
                                    .rounded_full()
                                    .invisible()
                                    .group_hover("epub-row", |s| s.visible())
                                    .cursor_pointer()
                                    .hover(|s| s.bg(hsla(c.line)))
                                    .tooltip(|window, cx| Tooltip::new("Remove bookmark").build(window, cx))
                                    .child(icons::icon("x", 17., hsla(c.muted)))
                                    .on_click(cx.listener(move |this, _, _, cx| this.remove_bookmark(&removed, cx))),
                            )
                    }))
                    .when_some(note, |this, path| this.child(note_button("epub-open-bookmarks-note", "Open bookmarks note", path)))
                    .into_any_element()
            }
            SidebarTab::Notes => {
                let highlights = self.listed_highlights();
                let comments = self.comments();
                let note = self.book_note();
                div()
                    .flex()
                    .flex_col()
                    .when(highlights.is_empty(), |this| this.child(empty("No highlights yet. Select text on the page to highlight it and add a note.")))
                    .children(highlights.into_iter().enumerate().map(|(index, item)| {
                        let target = item.cfi.clone();
                        let (path, position) = (item.note_path.clone(), item.position);
                        let comment = comments.get(&item.cfi).cloned();
                        div()
                            .id(("epub-note-row", index))
                            .group("epub-row")
                            .flex()
                            .items_start()
                            .gap(px(2.))
                            .child(
                                div()
                                    .id(("epub-note-go", index))
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .px(px(10.))
                                    .py(px(8.))
                                    .rounded(px(6.))
                                    .text_size(px(13.))
                                    .line_height(relative(1.5))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(hsla(c.hover)))
                                    .child(div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(hsla(c.ui_muted)).child(if item.chapter.is_empty() { "Highlight".to_owned() } else { item.chapter.clone() }))
                                    .child(div().pl(px(9.)).border_l(px(3.)).border_color(swatch_color(item.color)).line_clamp(4).child(if item.text.is_empty() { "Highlighted passage".to_owned() } else { item.text.clone() }))
                                    .when_some(comment, |this, comment| this.child(div().mt(px(2.)).pl(px(12.)).text_color(hsla(c.ui_muted)).line_clamp(3).child(comment)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.go_to(epub_engine::Target::Cfi(target.clone()), cx);
                                        this.set_sidebar(None, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .id(("epub-note-open", index))
                                    .mt(px(4.))
                                    .p(px(6.))
                                    .rounded_full()
                                    .invisible()
                                    .group_hover("epub-row", |s| s.visible())
                                    .cursor_pointer()
                                    .hover(|s| s.bg(hsla(c.line)))
                                    .child(icons::icon("notebook-text", 17., hsla(c.muted)))
                                    .on_click(cx.listener(move |this, _, _, cx| this.show_in_note(path.clone(), Some(position), cx))),
                            )
                    }))
                    .when_some(note, |this, path| this.child(note_button("epub-open-book-note", "Open highlights note", path)))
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
            .bg(hsla(c.raised))
            .border_r_1()
            .border_color(hsla(c.line))
            .shadow_lg()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(div().id("epub-sidebar-list").flex_1().min_h_0().overflow_y_scroll().px(px(12.)).pb(px(12.)).child(list))
            .into_any_element()
    }

    fn toc_rows(&self, items: &[TocItem], depth: usize, current: &str, out: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let c = self.colors;
        for item in items {
            let index = out.len();
            let active = !item.label.is_empty() && item.label == current;
            let href = item.href.clone();
            out.push(
                div()
                    .id(("epub-toc", index))
                    .ml(px(14. * depth as f32))
                    .w_full()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(6.))
                    .text_size(px(13.))
                    .line_height(relative(1.5))
                    .cursor_pointer()
                    .when(active, |this| this.bg(hsla(c.accent_soft)).text_color(hsla(c.accent)))
                    .when(!active, |this| this.hover(|s| s.bg(hsla(c.hover))))
                    .child(if item.label.is_empty() { "Untitled chapter".to_owned() } else { item.label.clone() })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(href) = href.clone() {
                            this.go_to(epub_engine::Target::Href(href), cx);
                        }
                        this.set_sidebar(None, cx);
                    }))
                    .into_any_element(),
            );
            self.toc_rows(&item.subitems, depth + 1, current, out, cx);
        }
    }

    pub(super) fn render_settings(&mut self, narrow: bool, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let c = self.colors;
        let p = self.prefs;
        let fixed = self.fixed();
        let changed = p != ReaderPreferences::default();
        let palette = crate::appearance::colors(cx).palette().clone();
        let row = |label: &'static str, control: AnyElement| div().flex().flex_col().gap(px(8.)).child(div().text_size(px(12.)).text_color(hsla(c.muted)).child(label)).child(control);
        let group = || div().flex().p(px(2.)).gap(px(2.)).rounded(px(9.)).bg(hsla(c.fill));
        let segment = |id: SharedString, content: AnyElement, checked: bool| {
            div()
                .id(id)
                .flex_1()
                .min_h(px(32.))
                .px(px(8.))
                .py(px(5.))
                .rounded(px(7.))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .text_size(px(12.))
                .cursor_pointer()
                .when(checked, |this| this.bg(hsla(c.bg)).shadow_sm().font_weight(FontWeight::SEMIBOLD))
                .when(!checked, |this| this.hover(|s| s.bg(hsla(c.line))))
                .child(content)
        };
        let stepper = |id: &'static str, value: String, less: Option<Box<dyn Fn(&mut ReaderPreferences)>>, more: Option<Box<dyn Fn(&mut ReaderPreferences)>>, less_icon: AnyElement, more_icon: AnyElement, cx: &mut Context<Self>| {
            let button = |which: &'static str, change: Option<Box<dyn Fn(&mut ReaderPreferences)>>, icon: AnyElement, cx: &mut Context<Self>| {
                let enabled = change.is_some();
                div()
                    .id(SharedString::from(format!("{id}-{which}")))
                    .w(px(52.))
                    .flex_none()
                    .min_h(px(32.))
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(!enabled, |this| this.opacity(0.4))
                    .when(enabled, |this| this.cursor_pointer().hover(|s| s.bg(hsla(c.line))))
                    .child(icon)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(change) = &change {
                            this.change_preferences(|p| change(p), cx);
                        }
                    }))
            };
            group()
                .child(button("less", less, less_icon, cx))
                .child(div().flex_1().flex().items_center().justify_center().text_size(px(12.)).child(value))
                .child(button("more", more, more_icon, cx))
                .into_any_element()
        };
        let switch = |id: &'static str, on: bool| {
            div()
                .id(id)
                .w(px(36.))
                .h(px(21.))
                .p(px(2.))
                .rounded(px(12.))
                .flex_none()
                .flex()
                .bg(hsla(if on { c.accent } else { c.line }))
                .child(div().size(px(17.)).rounded_full().bg(hsla(c.bg)).shadow_sm().when(on, |this| this.ml(px(15.))))
        };
        let switch_row = |id: &'static str, icon: &'static str, title: &'static str, detail: &'static str, on: bool, toggle: fn(&mut ReaderPreferences), cx: &mut Context<Self>| {
            div()
                .id(SharedString::from(format!("{id}-row")))
                .flex()
                .items_center()
                .gap(px(10.))
                .cursor_pointer()
                .child(icons::icon(icon, 16., hsla(c.muted)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).child(title))
                        .child(div().mt(px(2.)).text_size(px(11.5)).line_height(relative(1.4)).text_color(hsla(c.muted)).child(detail)),
                )
                .child(switch(id, on))
                .on_click(cx.listener(move |this, _, _, cx| this.change_preferences(toggle, cx)))
        };
        let size = p.size;
        let text_size = stepper(
            "epub-size",
            format!("{size}px"),
            (!fixed && size > epub::preferences::MIN_SIZE).then(|| Box::new(|p: &mut ReaderPreferences| p.size -= 1) as Box<dyn Fn(&mut ReaderPreferences)>),
            (!fixed && size < epub::preferences::MAX_SIZE).then(|| Box::new(|p: &mut ReaderPreferences| p.size += 1) as Box<dyn Fn(&mut ReaderPreferences)>),
            div().font_family("Charter").text_size(px(13.)).child("A").into_any_element(),
            div().font_family("Charter").text_size(px(19.)).child("A").into_any_element(),
            cx,
        );
        let themes = div().flex().gap(px(6.)).children(THEMES.iter().map(|&(theme, label)| {
            let colors = ReaderColors::new(theme, &palette);
            let ink = if theme == PageTheme::App { palette.get(note_model::palette::Var::NoteText).unwrap_or(colors.text) } else { colors.text };
            let checked = p.theme == theme;
            div()
                .id(SharedString::from(format!("epub-theme-{label}")))
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.))
                .py(px(8.))
                .px(px(2.))
                .rounded(px(9.))
                .text_size(px(11.5))
                .cursor_pointer()
                .text_color(hsla(if checked { c.text } else { c.muted }))
                .when(checked, |this| this.bg(hsla(c.fill)).border_1().border_color(hsla(c.accent)))
                .child(
                    div()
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
                        .child("Aa"),
                )
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| this.change_preferences(|p| p.theme = theme, cx)))
        }));
        let fonts = div().flex().gap(px(6.)).children(FONTS.iter().map(|&(font, label)| {
            let checked = p.font == font;
            div()
                .id(SharedString::from(format!("epub-font-{label}")))
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.))
                .py(px(8.))
                .px(px(2.))
                .rounded(px(9.))
                .text_size(px(11.5))
                .cursor_pointer()
                .text_color(hsla(if checked { c.text } else { c.muted }))
                .when(checked, |this| this.bg(hsla(c.fill)).border_1().border_color(hsla(c.accent)))
                .child(div().text_size(px(22.)).line_height(relative(1.2)).text_color(hsla(c.text)).font_family(font_family(font)).when(font == BookFont::Original, |this| this.italic()).child("Aa"))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| this.change_preferences(|p| p.font = font, cx)))
        }));
        let strength = |label: &'static str, value: epub::bionic::Strength, cx: &mut Context<Self>| {
            segment(SharedString::from(format!("epub-strength-{label}")), div().child(label).into_any_element(), p.bionic_strength == value)
                .on_click(cx.listener(move |this, _, _, cx| this.change_preferences(|p| p.bionic_strength = value, cx)))
        };
        let mut panel = div()
            .id("epub-settings")
            .absolute()
            .top(px(54.))
            .when(narrow, |this| this.left(px(10.)).right(px(10.)))
            .when(!narrow, |this| this.right(px(12.)).w(px(324.)))
            .max_h(px((f32::from(self.reading_bounds.get().size.height) - 66.).max(120.)))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(16.))
            .pt(px(14.))
            .px(px(14.))
            .pb(px(16.))
            .border_1()
            .border_color(hsla(c.line))
            .rounded(px(12.))
            .bg(hsla(c.raised))
            .text_color(hsla(c.text))
            .text_size(px(13.))
            .shadow_lg()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child("Reader settings"))
                    .child(
                        div()
                            .id("epub-reset")
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .px(px(8.))
                            .py(px(4.))
                            .rounded(px(6.))
                            .text_size(px(12.))
                            .text_color(hsla(c.muted))
                            .when(!changed, |this| this.opacity(0.5))
                            .when(changed, |this| this.cursor_pointer().hover(|s| s.bg(hsla(c.line))))
                            .child(icons::icon("rotate-ccw", 14., hsla(c.muted)))
                            .child("Reset")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if changed {
                                    this.reset_preferences(cx);
                                }
                            })),
                    ),
            )
            .when(fixed, |this| this.child(div().text_color(hsla(c.muted)).line_height(relative(1.5)).child("This book has a fixed page layout, so only the page colour applies.")))
            .child(row("Text size", text_size))
            .child(row("Page", themes.into_any_element()));
        if !fixed {
            panel = panel.child(row("Font", fonts.into_any_element())).child(switch_row(
                "epub-bionic",
                "bold",
                "Emphasise word beginnings",
                "Bold the opening letters of each word in Latin, Cyrillic and Greek text",
                p.bionic,
                |p| p.bionic = !p.bionic,
                cx,
            ));
            if p.bionic {
                panel = panel.child(
                    group()
                        .child(strength("Light", epub::bionic::Strength::Light, cx))
                        .child(strength("Medium", epub::bionic::Strength::Medium, cx))
                        .child(strength("Strong", epub::bionic::Strength::Strong, cx)),
                );
            }
            let more = self.more_open;
            panel = panel.child(
                div()
                    .id("epub-more")
                    .flex()
                    .items_center()
                    .justify_between()
                    .mx(px(-4.))
                    .pt(px(8.))
                    .px(px(4.))
                    .border_t_1()
                    .border_color(hsla(c.line))
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .child("More options")
                    .child(icons::icon(if more { "chevron-up" } else { "chevron-down" }, 16., hsla(c.text)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.more_open = !this.more_open;
                        cx.notify();
                    })),
            );
            if more {
                let choice = |id: &str, label: AnyElement, checked: bool, set: Box<dyn Fn(&mut ReaderPreferences)>, cx: &mut Context<Self>| {
                    segment(SharedString::from(id.to_owned()), label, checked).on_click(cx.listener(move |this, _, _, cx| this.change_preferences(|p| set(p), cx)))
                };
                let layout = group()
                    .child(choice("epub-spread-auto", div().flex().items_center().gap(px(8.)).child(icons::icon("columns-2", 15., hsla(c.text))).child("Two pages").into_any_element(), p.spread == Spread::Auto, Box::new(|p| p.spread = Spread::Auto), cx))
                    .child(choice("epub-spread-single", div().flex().items_center().gap(px(8.)).child(icons::icon("square", 15., hsla(c.text))).child("Single page").into_any_element(), p.spread == Spread::Single, Box::new(|p| p.spread = Spread::Single), cx));
                let widths = group()
                    .child(choice("epub-width-narrow", div().child("Narrow").into_any_element(), p.width == ColumnWidth::Narrow, Box::new(|p| p.width = ColumnWidth::Narrow), cx))
                    .child(choice("epub-width-medium", div().child("Medium").into_any_element(), p.width == ColumnWidth::Medium, Box::new(|p| p.width = ColumnWidth::Medium), cx))
                    .child(choice("epub-width-wide", div().child("Wide").into_any_element(), p.width == ColumnWidth::Wide, Box::new(|p| p.width = ColumnWidth::Wide), cx));
                let spacing = group()
                    .child(choice("epub-line-tight", div().child("Tight").into_any_element(), p.line_spacing == LineSpacing::Tight, Box::new(|p| p.line_spacing = LineSpacing::Tight), cx))
                    .child(choice("epub-line-normal", div().child("Normal").into_any_element(), p.line_spacing == LineSpacing::Normal, Box::new(|p| p.line_spacing = LineSpacing::Normal), cx))
                    .child(choice("epub-line-loose", div().child("Loose").into_any_element(), p.line_spacing == LineSpacing::Loose, Box::new(|p| p.line_spacing = LineSpacing::Loose), cx));
                let spacings = epub::preferences::PARAGRAPH_SPACINGS;
                let index = spacings.iter().position(|s| *s == p.paragraphs).unwrap_or(0);
                let paragraphs = stepper(
                    "epub-paragraphs",
                    paragraph_label(p.paragraphs),
                    (index > 0).then(|| Box::new(move |p: &mut ReaderPreferences| p.paragraphs = spacings[index - 1]) as Box<dyn Fn(&mut ReaderPreferences)>),
                    (index + 1 < spacings.len()).then(|| Box::new(move |p: &mut ReaderPreferences| p.paragraphs = spacings[index + 1]) as Box<dyn Fn(&mut ReaderPreferences)>),
                    icons::icon("minus", 15., hsla(c.text)).into_any_element(),
                    icons::icon("plus", 15., hsla(c.text)).into_any_element(),
                    cx,
                );
                let contrasts = [Contrast::Soft, Contrast::Normal, Contrast::Crisp];
                let at = contrasts.iter().position(|v| *v == p.contrast).unwrap_or(1);
                let contrast = stepper(
                    "epub-contrast",
                    ["Soft", "Normal", "Crisp"][at].to_owned(),
                    (at > 0).then(|| Box::new(move |p: &mut ReaderPreferences| p.contrast = contrasts[at - 1]) as Box<dyn Fn(&mut ReaderPreferences)>),
                    (at + 1 < 3).then(|| Box::new(move |p: &mut ReaderPreferences| p.contrast = contrasts[at + 1]) as Box<dyn Fn(&mut ReaderPreferences)>),
                    icons::icon("minus", 15., hsla(c.text)).into_any_element(),
                    icons::icon("plus", 15., hsla(c.text)).into_any_element(),
                    cx,
                );
                panel = panel.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(16.))
                        .child(row("Layout", layout.into_any_element()))
                        .child(row("Column width", widths.into_any_element()))
                        .child(row("Line spacing", spacing.into_any_element()))
                        .child(row("Space between paragraphs", paragraphs))
                        .child(row("Text contrast", contrast))
                        .child(switch_row("epub-justify", "text-align-justify", "Justify text", "Even right edge with hyphenation, like a printed book", p.justify, |p| p.justify = !p.justify, cx)),
                );
            }
        }
        panel.into_any_element()
    }

    /// The selection menu, or the highlight editor.
    pub(super) fn render_menus(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.colors;
        let container = self.reading_bounds.get();
        let place = |anchor: Bounds<Pixels>, width: f32, height: f32| {
            // Above the passage, or below it near the top; inside the reader.
            let (gap, margin) = (10., 8.);
            let center = f32::from(anchor.center().x - container.left());
            let left = (center - width / 2.).clamp(margin, (f32::from(container.size.width) - width - margin).max(margin));
            let above = f32::from(anchor.top() - container.top()) - gap - height;
            let top = if above >= margin { above } else { (f32::from(container.size.height) - height - margin).min(f32::from(anchor.bottom() - container.top()) + gap) };
            (px(left), px(top.max(margin)))
        };
        let swatches = |value: Option<HighlightColor>, editor: bool, cx: &mut Context<Self>| {
            div().flex().gap(px(2.)).children(HighlightColor::ALL.iter().map(|&color| {
                let checked = value == Some(color);
                div()
                    .id(SharedString::from(format!("epub-swatch-{}{}", color.id(), if editor { "-edit" } else { "" })))
                    .size(px(30.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(hsla(c.fill)))
                    .tooltip(move |window, cx| Tooltip::new(color.label()).build(window, cx))
                    .child(
                        div()
                            .size(px(18.))
                            .rounded_full()
                            .bg(swatch_color(color))
                            .when(checked, |this| this.border_2().border_color(hsla(c.text))),
                    )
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
        let frame = |id: &'static str| {
            div()
                .id(id)
                .absolute()
                .flex()
                .items_center()
                .gap(px(2.))
                .p(px(4.))
                .border_1()
                .border_color(hsla(c.line))
                .rounded(px(12.))
                .bg(hsla(c.raised))
                .text_color(hsla(c.text))
                .text_size(px(12.5))
                .shadow_lg()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };
        if let Some(selection) = self.selection.clone().filter(|s| !s.dragging && !self.fixed()) {
            let anchor = self.anchor_of(&selection.rects)?;
            let (left, top) = place(anchor, 214., 40.);
            let last = self.last_color;
            return Some(
                frame("epub-selection-menu")
                    .left(left)
                    .top(top)
                    .child(swatches(Some(last), false, cx))
                    .child(div().w(px(1.)).h(px(20.)).mx(px(4.)).bg(hsla(c.line)))
                    .child(
                        div()
                            .id("epub-selection-note")
                            .h(px(30.))
                            .px(px(10.))
                            .rounded(px(8.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .cursor_pointer()
                            .hover(|s| s.bg(hsla(c.fill)))
                            .child(icons::icon("notebook-pen", 16., hsla(c.text)))
                            .child("Note")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let anchor = this.selection.as_ref().and_then(|s| this.anchor_of(&s.rects));
                                this.highlight_selection(last, true, anchor, cx);
                            })),
                    )
                    .child(
                        div()
                            .id("epub-selection-copy")
                            .size(px(30.))
                            .rounded(px(8.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(hsla(c.fill)))
                            .tooltip(|window, cx| Tooltip::new("Copy quote with link").build(window, cx))
                            .child(icons::icon("copy", 16., hsla(c.muted)))
                            .on_click(cx.listener(|this, _, _, cx| this.copy_quote(cx))),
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
            let field = cx.new(|cx| gpui_kit::component::input::TextareaState::new(window, cx).placeholder("Add a note…").default_value(initial));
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
            .when(!editable, |this| this.child(div().min_w_0().px(px(6.)).overflow_hidden().text_ellipsis().whitespace_nowrap().text_size(px(12.)).text_color(hsla(c.muted)).child(format!("From {source}"))))
            .child(div().flex_1())
            .child(
                div()
                    .id("epub-highlight-open")
                    .size(px(30.))
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(hsla(c.fill)))
                    .tooltip(move |window, cx| Tooltip::new(if editable { "Show in book note" } else { "Open the note" }).build(window, cx))
                    .child(icons::icon("notebook-text", 16., hsla(c.muted)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.close_editor(cx);
                        if let Some(target) = target.clone() {
                            this.show_in_note(target, at, cx);
                        }
                    })),
            )
            .when(editable, |this| {
                this.child(
                    div()
                        .id("epub-highlight-remove")
                        .size(px(30.))
                        .rounded(px(8.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(hsla(c.fill)))
                        .tooltip(|window, cx| Tooltip::new("Remove highlight").build(window, cx))
                        .child(icons::icon("trash", 16., hsla(c.muted)))
                        .on_click(cx.listener(|this, _, _, cx| this.remove_highlight(cx))),
                )
            });
        let mut panel = frame("epub-highlight-editor").left(left).top(top).w(px(300.)).flex_col().items_stretch().gap(px(6.)).p(px(6.)).child(bar);
        if let Some(field) = &self.comment {
            panel = panel.child(
                div()
                    .min_h(px(58.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(hsla(c.line))
                    .bg(hsla(c.bg))
                    .text_size(px(13.))
                    .child(gpui_kit::component::input::Textarea::new(field).appearance(false).h(px(58.))),
            );
        }
        Some(panel.into_any_element())
    }
}
