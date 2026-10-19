//! The pane's chrome, as `PdfPane.tsx` and `pdf.css` draw it: the header
//! (`.editor-toolbar`: back, forward and the path), the toolbar
//! (`.pdf-toolbar`), the search bar (`.pdf-search`), the reading area with
//! the sidebar beside it, the opening and failure message (`.pdf-message`),
//! the feedback toast (`.pdf-feedback`) and the selection menu.
//!
//! Differences from the Electron toolbar: its two option forms (view and
//! capture options) are menus with submenus here, and "Add to chat" is left
//! out until the native app has chat.

use super::layout::{ScrollMode, SpreadMode};
use super::links::{self, CopyFormat, DisplayFormat};
use super::{PdfPane, Status};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use note_model::palette::Var;

/// `.icon-button` in the toolbar: a 30 px box with a 15 px icon.
const BUTTON: f32 = crate::icons::boxes::ICON_BUTTON;

impl PdfPane {
    /// A toolbar button: `--muted`, hover tint, `aria-pressed` in the accent
    /// on `--accent-soft`, dimmed when disabled.
    fn tool(&self, id: &'static str, icon: &'static str, label: &'static str, enabled: bool, pressed: bool, cx: &mut Context<Self>, on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static) -> Stateful<Div> {
        let colors = crate::appearance::colors(cx).clone();
        let (muted, hover, accent, soft) = (colors[Var::Muted], colors[Var::Hover], colors[Var::Accent], colors[Var::AccentSoft]);
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(BUTTON))
            .rounded(px(5.))
            .when(pressed, |this| this.bg(soft))
            .when(!enabled, |this| this.opacity(0.4))
            .when(enabled && !pressed, |this| this.hover(move |s| s.bg(hover)))
            .child(crate::icons::icon(icon, crate::icons::PANE, if pressed { accent } else { muted }))
            .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(label).build(window, cx))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                if enabled {
                    on_click(this, window, cx);
                }
            }))
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = crate::appearance::colors(cx).clone();
        let (muted, hover, hover_text) = (colors[Var::Muted], colors[Var::Hover], colors[Var::HoverText]);
        let (back, forward) = self.history;
        let nav = |id: &'static str, icon: &'static str, enabled: bool, direction: i32, cx: &mut Context<Self>| {
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .size(px(crate::icons::boxes::NOTE_NAV))
                .rounded(px(5.))
                .when(!enabled, |this| this.opacity(0.4))
                .when(enabled, |this| this.hover(|s| s.bg(hover).text_color(hover_text)))
                .child(crate::icons::icon(icon, crate::icons::NAV, muted))
                .on_click(cx.listener(move |_, event: &ClickEvent, _, cx| {
                    if enabled && event.standard_click() {
                        cx.emit(super::PdfPaneEvent::Navigate(direction));
                    }
                }))
        };
        h_flex()
            .h(px(36.))
            .flex_shrink_0()
            .px(px(16.))
            .items_center()
            .bg(colors[Var::NoteSurface])
            .child(div().w(px(116.)).flex_none().flex().gap(px(2.)).child(nav("pdf-back", "arrow-left", back, -1, cx)).child(nav("pdf-forward", "arrow-right", forward, 1, cx)))
            .child(div().flex_1().min_w_0().flex().justify_center().overflow_hidden().whitespace_nowrap().text_ellipsis().px(px(12.)).text_size(px(12.)).text_color(muted).child(self.path.clone()))
            .child(div().w(px(116.)).flex_none())
    }

    fn render_toolbar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = crate::appearance::colors(cx).clone();
        let ready = self.is_ready();
        let pages = self.page_count();
        let page = self.page;
        let has_passages = !self.passages.is_empty();
        let field = |input: &Entity<InputState>| {
            div()
                .w(px(44.))
                .flex_none()
                .child(Input::new(input).small().text_size(px(12.)).disabled(!ready))
        };
        let small = |text: String| div().flex_none().text_size(px(12.)).text_color(colors[Var::Muted]).whitespace_nowrap().child(text);
        let zoom = self.zoom.clone();
        let pane = cx.entity();
        // The zoom `<select>`: presets and the current custom value.
        let zoom_select = {
            let pane = pane.clone();
            let current = zoom.clone();
            gpui_kit::component::button::Button::new("pdf-zoom-select")
                .label(links::zoom_label(&zoom))
                .small()
                .outline()
                .dropdown_caret(true)
                .w(px(94.))
                .disabled(!ready)
                .dropdown_menu(move |mut menu, _, _| {
                    let mut values: Vec<String> = links::ZOOM_VALUES.iter().map(|v| (*v).to_owned()).collect();
                    if !values.contains(&current) {
                        values.insert(0, current.clone());
                    }
                    for value in values {
                        let pane = pane.clone();
                        let checked = value == current;
                        menu = menu.item(PopupMenuItem::new(links::zoom_label(&value)).checked(checked).on_click(move |_, _, cx| {
                            pane.update(cx, |pane, cx| pane.set_zoom(&value, cx));
                        }));
                    }
                    menu
                })
        };
        let palette = {
            let mut group = h_flex().gap(px(2.)).items_center();
            let choices: Vec<(String, Option<String>)> = std::iter::once((String::new(), None)).chain(links::COLORS.iter().map(|(name, hex)| ((*name).to_owned(), Some((*hex).to_owned())))).collect();
            for (index, (name, fill)) in choices.into_iter().enumerate() {
                let pressed = self.prefs.color == name;
                let ring = colors[Var::Accent];
                let swatch = div().size(px(20.)).rounded_full().border_1().border_color(colors[Var::Muted]).when_some(fill.as_deref().and_then(links::rgb), |this, [r, g, b]| {
                    this.bg(Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a: 1. })
                });
                let label: SharedString = if name.is_empty() { "No highlight color".into() } else { format!("{name} — select color and copy").into() };
                let value = name.clone();
                group = group.child(
                    div()
                        .id(("pdf-color", index))
                        .size(px(28.))
                        .p(px(4.))
                        .rounded(px(5.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(pressed, |this| this.border_1().border_color(ring))
                        .hover(|s| s.bg(colors[Var::Hover]))
                        .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(label.clone()).build(window, cx))
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_color(&value, cx)))
                        .child(swatch),
                );
            }
            group
        };
        let view_options = {
            let pane = pane.clone();
            let (scroll, spread) = (self.scroll_mode, self.spread_mode);
            crate::icons::button("pdf-view-options", "ellipsis", crate::icons::PANE, BUTTON, colors[Var::Muted]).dropdown_menu(move |menu, window, cx| {
                let (scroll_pane, spread_pane, first, last) = (pane.clone(), pane.clone(), pane.clone(), pane.clone());
                menu.submenu("Scroll", window, cx, move |mut menu, _, _| {
                    for (mode, label) in ScrollMode::LABELS {
                        let pane = scroll_pane.clone();
                        menu = menu.item(PopupMenuItem::new(label).checked(mode == scroll).on_click(move |_, _, cx| pane.update(cx, |pane, cx| pane.set_modes(mode, spread, cx))));
                    }
                    menu
                })
                .submenu("Spreads", window, cx, move |mut menu, _, _| {
                    for (mode, label) in SpreadMode::LABELS {
                        let pane = spread_pane.clone();
                        menu = menu.item(PopupMenuItem::new(label).checked(mode == spread).on_click(move |_, _, cx| pane.update(cx, |pane, cx| pane.set_modes(scroll, mode, cx))));
                    }
                    menu
                })
                .separator()
                .item(PopupMenuItem::new("First page").on_click(move |_, _, cx| first.update(cx, |pane, cx| pane.go(1, cx))))
                .item(PopupMenuItem::new("Last page").on_click(move |_, _, cx| last.update(cx, |pane, cx| {
                    let count = pane.page_count();
                    pane.go(count, cx)
                })))
            })
        };
        let capture_options = {
            let pane = pane.clone();
            let (format, display, auto) = (self.prefs.format, self.prefs.display, self.prefs.auto_copy);
            crate::icons::button("pdf-capture-options", "chevron-down", crate::icons::PANE, BUTTON, colors[Var::Muted]).dropdown_menu(move |menu, window, cx| {
                let (format_pane, display_pane, auto_pane) = (pane.clone(), pane.clone(), pane.clone());
                menu.submenu("Copy format", window, cx, move |mut menu, _, _| {
                    for value in CopyFormat::ALL {
                        let pane = format_pane.clone();
                        menu = menu.item(PopupMenuItem::new(value.label()).checked(value == format).on_click(move |_, _, cx| pane.update(cx, |pane, cx| pane.set_format(value, cx))));
                    }
                    menu
                })
                .submenu("Link text", window, cx, move |mut menu, _, _| {
                    for value in DisplayFormat::ALL {
                        let pane = display_pane.clone();
                        menu = menu.item(PopupMenuItem::new(value.label()).checked(value == display).on_click(move |_, _, cx| pane.update(cx, |pane, cx| pane.set_display(value, cx))));
                    }
                    menu
                })
                .item(PopupMenuItem::new("Copy when text is selected").checked(auto).on_click(move |_, _, cx| auto_pane.update(cx, |pane, cx| pane.set_auto_copy(!auto, cx))))
                .separator()
                .label("Choose a color to copy a source link with that highlight color.")
            })
        };
        let _ = window;
        let link_label = self.link_label();
        let web = self.web.is_some();
        h_flex()
            .flex_wrap()
            .flex_shrink_0()
            .items_center()
            .gap(px(6.))
            .px(px(12.))
            .py(px(7.))
            .border_b_1()
            .border_color(colors[Var::Border])
            .bg(colors[Var::Sidebar])
            .child(self.tool("pdf-sidebar-toggle", "panel-left", "Thumbnails and outline", ready, self.prefs.sidebar, cx, |this, _, cx| {
                let open = !this.prefs.sidebar;
                this.toggle_sidebar(open, cx)
            }))
            .child(
                h_flex()
                    .gap(px(4.))
                    .items_center()
                    .child(self.tool("pdf-zoom-out", "zoom-out", "Zoom out", ready, false, cx, |this, _, cx| this.step_zoom(-1, cx)))
                    .child(field(&self.zoom_input))
                    .child(small("%".into()))
                    .child(self.tool("pdf-zoom-in", "zoom-in", "Zoom in", ready, false, cx, |this, _, cx| this.step_zoom(1, cx))),
            )
            .child(
                h_flex()
                    .gap(px(4.))
                    .items_center()
                    .child(self.tool("pdf-previous", "chevron-left", "Previous page", ready && page > 1, false, cx, |this, _, cx| this.go(this.page - 1, cx)))
                    .child(field(&self.page_input))
                    .child(small(format!("/ {}", if pages > 0 { pages.to_string() } else { "—".into() })))
                    .child(self.tool("pdf-next", "chevron-right", "Next page", ready && page < pages, false, cx, |this, _, cx| this.go(this.page + 1, cx))),
            )
            .child(zoom_select)
            .child(self.tool("pdf-search", "search", "Search PDF (⌘F)", ready, self.search.open, cx, |this, window, cx| {
                if this.search.open { this.close_search(window, cx) } else { this.open_search(window, cx) }
            }))
            .child(self.tool("pdf-rotate", "rotate-cw", "Rotate clockwise", ready, false, cx, |this, _, cx| this.rotate(cx)))
            .child(self.tool("pdf-dark", "moon", if self.prefs.dark { "Show original PDF colors" } else { "Darken PDF pages and images" }, true, self.prefs.dark, cx, |this, _, cx| {
                let dark = !this.prefs.dark;
                this.set_dark(dark, cx)
            }))
            // Captures need the PDF in the vault (its source links name it):
            // a web PDF offers Save to vault instead.
            .when(!web, |bar| {
                bar.child(palette)
                    .child(self.tool("pdf-rectangle", "scan", "Drag an area to copy its source link", ready, self.rect_mode, cx, |this, _, cx| this.toggle_rect_mode(cx)))
                    .child(self.tool("pdf-annotate", "square-pen", "Create a linked note for your quote and comment", ready, false, cx, |this, _, cx| this.annotate(cx)))
            })
            .child(view_options)
            .when(!web, |bar| bar.child(capture_options))
            .when(web, |bar| {
                bar.child(
                    h_flex()
                        .ml_auto()
                        .gap(px(2.))
                        .items_center()
                        .child(self.tool("pdf-copy-text", "copy", "Copy the selected text", has_passages, false, cx, |this, window, cx| this.on_copy(&super::Copy, window, cx)))
                        .child(self.tool("pdf-download", "download", "Download: save a copy in your downloads folder", ready, false, cx, |_, _, cx| cx.emit(super::PdfPaneEvent::Download)))
                        .child(self.tool("pdf-save-to-vault", "folder-input", "Save to vault: copy this PDF into the vault's attachments", ready, false, cx, |_, _, cx| cx.emit(super::PdfPaneEvent::SaveToVault))),
                )
            })
            .when(!web, |bar| bar.child(
                h_flex()
                    .ml_auto()
                    .gap(px(2.))
                    .items_center()
                    .child(self.tool("pdf-copy-selection", "copy", "Copy selection using chosen format", ready, false, cx, |this, _, cx| {
                        let passages = this.passages.clone();
                        this.capture(&passages, None, cx)
                    }))
                    .child(self.tool("pdf-copy-quote", "quote", "Copy selected text as a quote with its source link", has_passages, false, cx, |this, _, cx| this.copy_link(true, cx)))
                    .child(self.tool("pdf-copy-link", "link", link_label, ready, false, cx, |this, _, cx| this.copy_link(false, cx))),
            ))
    }

    fn render_search(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = crate::appearance::colors(cx).clone();
        let status = if self.search.query.is_empty() { String::new() } else { format!("{} / {}", self.search.number(), self.search.total()) };
        h_flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(6.))
            .px(px(12.))
            .py(px(8.))
            .border_b_1()
            .border_color(colors[Var::Border])
            .child(crate::icons::icon("search", crate::icons::PANE, colors[Var::Muted]))
            .child(div().flex_1().min_w_0().child(Input::new(&self.search_input).small()))
            .child(div().text_size(px(12.)).text_color(colors[Var::Muted]).whitespace_nowrap().child(status))
            .child(self.tool("pdf-search-previous", "chevron-left", "Previous match", true, false, cx, |this, _, cx| this.find_again(true, cx)))
            .child(self.tool("pdf-search-next", "chevron-right", "Next match", true, false, cx, |this, _, cx| this.find_again(false, cx)))
            .child(self.tool("pdf-search-close", "x", "Close PDF search", true, false, cx, |this, window, cx| this.close_search(window, cx)))
    }

    fn render_message(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let colors = crate::appearance::colors(cx).clone();
        let base = || {
            v_flex()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .p(px(24.))
                .gap(px(8.))
                .bg(colors[Var::NoteSurface])
                .text_color(colors[Var::Text])
        };
        match &self.status {
            Status::Ready => None,
            Status::Opening => Some(base().text_size(px(13.)).child("Opening PDF…").into_any_element()),
            Status::Failed(message) => Some(
                base()
                    .child(div().font_weight(FontWeight::BOLD).child("Couldn’t open this PDF"))
                    .child(div().max_w(px(320.)).text_center().text_color(colors[Var::Muted]).child(message.clone()))
                    .child(
                        gpui_kit::component::button::Button::new("pdf-retry")
                            .label("Try again")
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
                    )
                    .into_any_element(),
            ),
        }
    }

    fn render_feedback(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (message, _) = self.feedback.as_ref()?;
        let colors = crate::appearance::colors(cx).clone();
        Some(
            div().absolute().bottom(px(18.)).left_0().right_0().flex().justify_center().child(
                div()
                    .px(px(14.))
                    .py(px(8.))
                    .rounded(px(6.))
                    .bg(colors[Var::Sidebar])
                    .border_1()
                    .border_color(colors[Var::Border])
                    .text_size(px(12.))
                    .text_color(colors[Var::Text])
                    .whitespace_nowrap()
                    .shadow_md()
                    .child(message.clone()),
            ),
        )
    }

    /// The selection menu (`ExplorerMenu` with the PDF's items).
    fn render_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let position = self.menu?;
        let colors = crate::appearance::colors(cx).clone();
        let format = self.prefs.format.label().to_lowercase();
        let has = !self.passages.is_empty();
        let item = |id: &'static str, icon: &'static str, label: String, enabled: bool, cx: &mut Context<Self>, action: fn(&mut Self, &mut Context<Self>)| {
            h_flex()
                .id(id)
                .gap(px(8.))
                .px(px(10.))
                .h(px(28.))
                .rounded(px(4.))
                .items_center()
                .text_size(px(12.5))
                .text_color(colors[Var::Text])
                .when(!enabled, |this| this.opacity(0.45))
                .when(enabled, |this| this.hover(|s| s.bg(colors[Var::Hover])))
                .child(crate::icons::icon(icon, crate::icons::NAV, colors[Var::Muted]))
                .child(label)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if enabled {
                        action(this, cx);
                    }
                    this.menu = None;
                    cx.notify();
                }))
        };
        let link_label = self.link_label().to_owned();
        let web = self.web.is_some();
        Some(deferred(
            anchored().position(position).child(
                v_flex()
                    .id("pdf-menu")
                    .occlude()
                    .min_w(px(220.))
                    .p(px(4.))
                    .rounded(px(6.))
                    .bg(colors[Var::Pane])
                    .border_1()
                    .border_color(colors[Var::Border])
                    .shadow_lg()
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        this.menu = None;
                        cx.notify();
                    }))
                    .when(web, |menu| {
                        menu.child(item("pdf-menu-copy-text", "copy", "Copy".into(), has, cx, |this, cx| {
                            let text = this.selected_text();
                            if !text.is_empty() {
                                super::copy_text(text, cx);
                            }
                        }))
                    })
                    .when(!web, |menu| {
                        menu.child(item("pdf-menu-copy", "copy", format!("Copy selection ({format})"), true, cx, |this, cx| {
                            let passages = this.passages.clone();
                            this.capture(&passages, None, cx)
                        }))
                        .child(item("pdf-menu-annotate", "square-pen", "Annotate in note".into(), true, cx, |this, cx| this.annotate(cx)))
                        .child(item("pdf-menu-quote", "copy", "Copy quote with source link".into(), has, cx, |this, cx| this.copy_link(true, cx)))
                        .child(item("pdf-menu-link", "link", link_label, true, cx, |this, cx| this.copy_link(false, cx)))
                    }),
            ),
        ))
    }

    /// Keeps the page and zoom fields in step with the view, except while
    /// one is being edited.
    fn sync_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending_page_input && !self.page_input.read(cx).focus_handle(cx).is_focused(window) {
            self.pending_page_input = false;
            let page = self.page.to_string();
            self.page_input.update(cx, |input, cx| input.set_value(page, window, cx));
        }
        if self.pending_zoom_input && !self.zoom_input.read(cx).focus_handle(cx).is_focused(window) {
            self.pending_zoom_input = false;
            let zoom = ((self.scale * 100.).round() as i64).to_string();
            self.zoom_input.update(cx, |input, cx| input.set_value(zoom, window, cx));
        }
    }

    // Actions (`onKeyDown` on `.pdf-pane`).

    fn on_find(&mut self, _: &super::Find, window: &mut Window, cx: &mut Context<Self>) {
        self.open_search(window, cx);
    }

    fn on_cancel(&mut self, _: &super::Cancel, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            cx.notify();
            return;
        }
        if self.search.open {
            self.close_search(window, cx);
        }
        self.clear_area(cx);
    }

    fn on_zoom_in(&mut self, _: &super::ZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        self.step_zoom(1, cx);
    }

    fn on_zoom_out(&mut self, _: &super::ZoomOut, _: &mut Window, cx: &mut Context<Self>) {
        self.step_zoom(-1, cx);
    }

    fn on_zoom_reset(&mut self, _: &super::ZoomReset, _: &mut Window, cx: &mut Context<Self>) {
        self.set_zoom("page-width", cx);
    }

    fn on_next_page(&mut self, _: &super::NextPage, _: &mut Window, cx: &mut Context<Self>) {
        self.go(self.page + 1, cx);
    }

    fn on_previous_page(&mut self, _: &super::PreviousPage, _: &mut Window, cx: &mut Context<Self>) {
        self.go(self.page.saturating_sub(1), cx);
    }

    fn on_copy(&mut self, _: &super::Copy, _: &mut Window, cx: &mut Context<Self>) {
        let text = self.selected_text();
        if !text.is_empty() {
            super::copy_text(text, cx);
        }
    }

    fn on_select_all(&mut self, _: &super::SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        let mut pages: Vec<usize> = self.texts.iter().filter(|(_, t)| !t.items.is_empty()).map(|(p, _)| *p).collect();
        pages.sort_unstable();
        if let (Some(&first), Some(&last)) = (pages.first(), pages.last()) {
            let end = self.texts[&last].items.len().saturating_sub(1);
            let units = self.texts[&last].items.get(end).map_or(0, |i| i.units);
            self.set_selection(Some((super::TextPos { page: first, item: 0, offset: 0 }, super::TextPos { page: last, item: end, offset: units })), cx);
        }
    }

    fn on_line_up(&mut self, _: &super::LineUp, _: &mut Window, cx: &mut Context<Self>) {
        self.scroll_by(0., -40., cx);
    }

    fn on_line_down(&mut self, _: &super::LineDown, _: &mut Window, cx: &mut Context<Self>) {
        self.scroll_by(0., 40., cx);
    }

    fn on_screen_up(&mut self, _: &super::ScreenUp, _: &mut Window, cx: &mut Context<Self>) {
        let step = (self.viewport.1 - 40.).max(40.);
        self.scroll_by(0., -step, cx);
    }

    fn on_screen_down(&mut self, _: &super::ScreenDown, _: &mut Window, cx: &mut Context<Self>) {
        let step = (self.viewport.1 - 40.).max(40.);
        self.scroll_by(0., step, cx);
    }

    fn on_top(&mut self, _: &super::Top, _: &mut Window, cx: &mut Context<Self>) {
        self.scroll_by(0., -self.scroll.1, cx);
    }

    fn on_bottom(&mut self, _: &super::Bottom, _: &mut Window, cx: &mut Context<Self>) {
        let max = self.max_scroll().1;
        self.scroll_by(0., max - self.scroll.1, cx);
    }
}

impl Render for PdfPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_fields(window, cx);
        let colors = crate::appearance::colors(cx).clone();
        let sidebar = self.prefs.sidebar && self.is_ready();
        // At 560 px or narrower, the sidebar overlays the reader
        // (`@container pdf-pane (max-width: 560px)`).
        let pane_width = self.pane_width();
        let overlay = sidebar && pane_width <= 560.;
        self.sidebar_overlaid = overlay;
        let width = self.sidebar_live.unwrap_or(self.prefs.sidebar_width).min(if overlay { (pane_width - 24.).max(220.) } else { (pane_width * 0.65).max(220.) });
        v_flex()
            .key_context(super::CONTEXT)
            .on_action(cx.listener(Self::on_find))
            .on_action(cx.listener(Self::on_cancel))
            .on_action(cx.listener(Self::on_zoom_in))
            .on_action(cx.listener(Self::on_zoom_out))
            .on_action(cx.listener(Self::on_zoom_reset))
            .on_action(cx.listener(Self::on_next_page))
            .on_action(cx.listener(Self::on_previous_page))
            .on_action(cx.listener(Self::on_copy))
            .on_action(cx.listener(Self::on_select_all))
            .on_action(cx.listener(Self::on_line_up))
            .on_action(cx.listener(Self::on_line_down))
            .on_action(cx.listener(Self::on_screen_up))
            .on_action(cx.listener(Self::on_screen_down))
            .on_action(cx.listener(Self::on_top))
            .on_action(cx.listener(Self::on_bottom))
            .size_full()
            .relative()
            .bg(colors[Var::NoteSurface])
            .child({
                let cell = self.bounds.clone();
                canvas(move |bounds, _, _| cell.set(bounds), |_, _, _, _| {}).absolute().size_full()
            })
            // A web PDF's header is the browser's toolbar.
            .when(self.web.is_none(), |this| this.child(self.render_header(cx)))
            .child(self.render_toolbar(window, cx))
            .when(self.search.open, |this| this.child(self.render_search(cx)))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .relative()
                    .when(sidebar, |this| {
                        let view = div().h_full().w(px(width as f32)).flex_none().child(self.sidebar_view.clone().cached(StyleRefinement::default().size_full()));
                        if overlay { this.child(view.absolute().top_0().left_0().bottom_0().occlude()) } else { this.child(view) }
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .relative()
                            .track_focus(&self.focus_handle)
                            .child(self.canvas.clone().cached(StyleRefinement::default().size_full()))
                            .children(self.render_message(cx))
                            .children(self.render_feedback(cx)),
                    ),
            )
            .children(self.render_menu(cx))
    }
}

impl Focusable for PdfPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
