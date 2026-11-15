//! The pane's chrome, as `PdfPane.tsx` and `pdf.css` draw it: the header
//! (`.editor-toolbar`: back, forward and the path), the toolbar
//! (`.pdf-toolbar`), the search bar (`.pdf-search`), the reading area with
//! the sidebar beside it, the opening and failure message (`.pdf-message`),
//! the feedback toast (`.pdf-feedback`) and the selection menu.
//!
//! The toolbar follows PDF Expert's rather than Electron's since October
//! 24, 2026 (Macklin: "matching a lot of PDF expert behavior on
//! controls"): one zoom control (a field and a menu), the highlights note,
//! dark pages, search and a menu of the rest. Colours show on the
//! selection bar, and the page number in the corner (`overlays`).

use super::layout::{ScrollMode, SpreadMode};
use super::links;
use super::{PdfPane, Status};
use ::ui::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ui::press::PressOutside as _;

/// `.icon-button` in the toolbar: a 30 px box with a 15 px icon.
const BUTTON: f32 = crate::icons::boxes::ICON_BUTTON;

impl PdfPane {
    /// A toolbar button: `--muted`, hover tint, `aria-pressed` in the accent
    /// on `--accent-soft`, dimmed when disabled.
    fn tool(
        &self,
        id: &'static str,
        icon: &'static str,
        label: &'static str,
        enabled: bool,
        pressed: bool,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let colors = *::ui::colors(cx);
        let (muted, hover, accent, soft) = (colors.muted_foreground, colors.hover, colors.accent, colors.accent_soft);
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
            .child(::ui::Icon::new(icon).size_px(px(crate::icons::PANE)).color(if pressed { accent } else { muted }))
            .tooltip(move |window, cx| ::ui::Tip::new(label).build(window, cx))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                if enabled {
                    on_click(this, window, cx);
                }
            }))
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = *::ui::colors(cx);
        let (muted, hover, hover_text) = (colors.muted_foreground, colors.hover, colors.hover_foreground);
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
                .child(::ui::Icon::new(icon).size(::ui::IconSize::Sm).color(muted))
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
            .bg(colors.document)
            .child(div().w(px(116.)).flex_none().flex().gap(px(2.)).child(nav("pdf-back", "arrow-left", back, -1, cx)).child(nav(
                "pdf-forward",
                "arrow-right",
                forward,
                1,
                cx,
            )))
            // The path in its own box, so it shrinks and ends in an ellipsis rather
            // than overflowing both sides of the centred row (as `note_pane`'s).
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .justify_center()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .px(px(12.))
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(div().min_w_0().overflow_hidden().child(self.path.clone())),
            )
            .child(div().w(px(116.)).flex_none())
    }

    fn render_toolbar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = *::ui::colors(cx);
        let ready = self.is_ready();
        let has_passages = !self.passages.is_empty();
        let pane = cx.entity();
        // PDF Expert's one zoom control (`PDFZoomToolbarItemView`): the
        // percentage to type, and a menu with zoom in and out, the fits
        // and the levels.
        let zoom_menu = {
            let pane = pane.clone();
            let current = self.zoom.clone();
            ::ui::Button::new("pdf-zoom-menu").icon("chevron-down").quiet().xsmall().disabled(!ready).dropdown_menu(
                move |mut menu, _, _| {
                    let (zoom_in, zoom_out) = (pane.clone(), pane.clone());
                    menu = menu
                        .item(
                            PopupMenuItem::new("Zoom In  ⌘+")
                                .on_click(move |_, _, cx| zoom_in.update(cx, |pane, cx| pane.step_zoom(1, cx))),
                        )
                        .item(
                            PopupMenuItem::new("Zoom Out  ⌘−")
                                .on_click(move |_, _, cx| zoom_out.update(cx, |pane, cx| pane.step_zoom(-1, cx))),
                        )
                        .separator();
                    for (index, value) in links::ZOOM_VALUES.iter().enumerate() {
                        if index == 2 {
                            menu = menu.separator();
                        }
                        let pane = pane.clone();
                        let value = (*value).to_owned();
                        let label = match value.as_str() {
                            "page-width" => "Fit Width".to_owned(),
                            "page-fit" => "Fit Page".to_owned(),
                            _ => links::zoom_label(&value),
                        };
                        menu = menu.item(
                            PopupMenuItem::new(label)
                                .checked(value == current)
                                .on_click(move |_, _, cx| pane.update(cx, |pane, cx| pane.set_zoom(&value, cx))),
                        );
                    }
                    menu
                },
            )
        };
        let zoom = ::ui::TextField::new(&self.zoom_input).xsmall().disabled(!ready).w(px(84.)).flex_none().trailing(zoom_menu);
        let more = {
            let pane = pane.clone();
            let (scroll, spread) = (self.scroll_mode, self.spread_mode);
            let (web, rect_mode) = (self.web.is_some(), self.rect_mode);
            ::ui::Button::new("pdf-more").icon("ellipsis").quiet().tooltip("More").dropdown_menu(move |menu, window, cx| {
                let (rotate, area, link, scroll_pane, spread_pane, first, last) =
                    (pane.clone(), pane.clone(), pane.clone(), pane.clone(), pane.clone(), pane.clone(), pane.clone());
                let menu = menu
                    .item(PopupMenuItem::new("Rotate clockwise").on_click(move |_, _, cx| rotate.update(cx, |pane, cx| pane.rotate(cx))));
                let menu = if web {
                    menu
                } else {
                    menu.item(
                        PopupMenuItem::new("Select an area")
                            .checked(rect_mode)
                            .on_click(move |_, _, cx| area.update(cx, |pane, cx| pane.toggle_rect_mode(cx))),
                    )
                    .item(
                        PopupMenuItem::new("Copy link to page")
                            .on_click(move |_, _, cx| link.update(cx, |pane, cx| pane.copy_link(false, cx))),
                    )
                };
                menu.separator()
                    .submenu("Scroll", window, cx, move |mut menu, _, _| {
                        for (mode, label) in ScrollMode::LABELS {
                            let pane = scroll_pane.clone();
                            menu = menu.item(
                                PopupMenuItem::new(label)
                                    .checked(mode == scroll)
                                    .on_click(move |_, _, cx| pane.update(cx, |pane, cx| pane.set_modes(mode, spread, cx))),
                            );
                        }
                        menu
                    })
                    .submenu("Spreads", window, cx, move |mut menu, _, _| {
                        for (mode, label) in SpreadMode::LABELS {
                            let pane = spread_pane.clone();
                            menu = menu.item(
                                PopupMenuItem::new(label)
                                    .checked(mode == spread)
                                    .on_click(move |_, _, cx| pane.update(cx, |pane, cx| pane.set_modes(scroll, mode, cx))),
                            );
                        }
                        menu
                    })
                    .separator()
                    .item(PopupMenuItem::new("First page").on_click(move |_, _, cx| first.update(cx, |pane, cx| pane.jump_to_page(1, cx))))
                    .item(PopupMenuItem::new("Last page").on_click(move |_, _, cx| {
                        last.update(cx, |pane, cx| {
                            let count = pane.page_count();
                            pane.jump_to_page(count, cx)
                        })
                    }))
            })
        };
        let _ = window;
        let web = self.web.is_some();
        let note = self.highlights_note().is_some();
        h_flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(6.))
            .px(px(12.))
            .py(px(7.))
            .border_b_1()
            .border_color(colors.border)
            .bg(colors.surface_sunken)
            .child(self.tool(
                "pdf-sidebar-toggle",
                "panel-left",
                "Thumbnails, outline and highlights",
                ready,
                self.prefs.sidebar,
                cx,
                |this, _, cx| {
                    let open = !this.prefs.sidebar;
                    this.toggle_sidebar(open, cx)
                },
            ))
            .child(zoom)
            // PDF Expert's zoom out and in beside the field, as one group.
            .child(
                h_flex()
                    .flex_none()
                    .items_center()
                    .child(self.tool("pdf-zoom-out", "minus", "Zoom out (⌘−)", ready, false, cx, |this, _, cx| this.step_zoom(-1, cx)))
                    .child(div().w(px(1.)).h(px(16.)).bg(colors.border))
                    .child(self.tool("pdf-zoom-in", "plus", "Zoom in (⌘+)", ready, false, cx, |this, _, cx| this.step_zoom(1, cx))),
            )
            .child(div().flex_1())
            .when(!web, |bar| {
                // Select an area (also in ⋯): a box for the chat, a highlight
                // or a link, as the browser's Mark an area button.
                let marking = self.rect_mode;
                bar.child(self.tool(
                    "pdf-area",
                    "square-dashed-mouse-pointer",
                    if marking { "Cancel selecting an area" } else { "Select an area for the chat or a highlight" },
                    ready,
                    marking,
                    cx,
                    |this, _, cx| this.toggle_rect_mode(cx),
                ))
            })
            .when(!web, |bar| {
                bar.child(self.tool(
                    "pdf-highlights-note",
                    "notebook-pen",
                    if note { "Open highlights note" } else { "Highlights note: made with the first highlight" },
                    ready && note,
                    false,
                    cx,
                    |this, _, cx| this.open_highlights_note(cx),
                ))
            })
            .child(self.tool(
                "pdf-dark",
                "moon",
                if self.prefs.dark { "Show original PDF colors" } else { "Darken PDF pages and images" },
                true,
                self.prefs.dark,
                cx,
                |this, _, cx| {
                    let dark = !this.prefs.dark;
                    this.set_dark(dark, cx)
                },
            ))
            .child(self.tool("pdf-search", "search", "Search PDF (⌘F)", ready, self.search.open, cx, |this, window, cx| {
                if this.search.open { this.close_search(window, cx) } else { this.open_search(window, cx) }
            }))
            .child(more)
            .when(web, |bar| {
                bar.child(self.tool("pdf-copy-text", "copy", "Copy the selected text", has_passages, false, cx, |this, window, cx| {
                    this.on_copy(&super::Copy, window, cx)
                }))
                .child(self.tool(
                    "pdf-download",
                    "download",
                    "Download: save a copy in your downloads folder",
                    ready,
                    false,
                    cx,
                    |_, _, cx| cx.emit(super::PdfPaneEvent::Download),
                ))
                .child(self.tool(
                    "pdf-save-to-vault",
                    "folder-input",
                    "Save to vault: copy this PDF into the vault's attachments",
                    ready,
                    false,
                    cx,
                    |_, _, cx| cx.emit(super::PdfPaneEvent::SaveToVault),
                ))
            })
    }

    fn render_search(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = *::ui::colors(cx);
        let status =
            if self.search.query.is_empty() { String::new() } else { format!("{} / {}", self.search.number(), self.search.total()) };
        h_flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(6.))
            .px(px(12.))
            .py(px(8.))
            .border_b_1()
            .border_color(colors.border)
            .child(::ui::TextField::new(&self.search_input).leading_icon("search").xsmall().flex_1().min_w_0())
            .child(div().text_size(px(12.)).text_color(colors.muted_foreground).whitespace_nowrap().child(status))
            .child(
                self.tool("pdf-search-previous", "chevron-left", "Previous match", true, false, cx, |this, _, cx| {
                    this.find_again(true, cx)
                }),
            )
            .child(self.tool("pdf-search-next", "chevron-right", "Next match", true, false, cx, |this, _, cx| this.find_again(false, cx)))
            .child(
                self.tool("pdf-search-close", "x", "Close PDF search", true, false, cx, |this, window, cx| this.close_search(window, cx)),
            )
    }

    fn render_message(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let colors = *::ui::colors(cx);
        let base = || {
            v_flex()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .p(px(24.))
                .gap(px(8.))
                .bg(colors.document)
                .text_color(colors.foreground)
        };
        match &self.status {
            Status::Ready => None,
            Status::Opening => Some(base().child(::ui::EmptyState::new("Opening PDF…").icon("file-text")).into_any_element()),
            Status::Failed(message) => Some(
                base()
                    .child(
                        ::ui::EmptyState::new("Couldn’t open this PDF").icon("file-x").description(message.clone()).action(
                            ::ui::Button::new("pdf-retry")
                                .label("Try again")
                                .icon("rotate-cw")
                                .secondary()
                                .on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
                        ),
                    )
                    .into_any_element(),
            ),
        }
    }

    fn render_feedback(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (message, _) = self.feedback.as_ref()?;
        let colors = *::ui::colors(cx);
        Some(
            div().absolute().bottom(px(18.)).left_0().right_0().flex().justify_center().child(
                div()
                    .px(px(14.))
                    .py(px(8.))
                    .rounded(px(6.))
                    .bg(colors.surface_sunken)
                    .border_1()
                    .border_color(colors.border)
                    .text_size(px(12.))
                    .text_color(colors.foreground)
                    .whitespace_nowrap()
                    .shadow_md()
                    .child(message.clone()),
            ),
        )
    }

    /// The selection menu (`ExplorerMenu` with the PDF's items).
    fn render_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let position = self.menu?;
        let colors = *::ui::colors(cx);
        let has = !self.passages.is_empty();
        let item = |id: &'static str,
                    icon: &'static str,
                    label: String,
                    enabled: bool,
                    cx: &mut Context<Self>,
                    action: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            h_flex()
                .id(id)
                .gap(px(8.))
                .px(px(10.))
                .h(px(28.))
                .rounded(px(4.))
                .items_center()
                .text_size(px(12.5))
                .text_color(colors.foreground)
                .when(!enabled, |this| this.opacity(0.45))
                .when(enabled, |this| this.hover(|s| s.bg(colors.hover)))
                .child(::ui::Icon::new(icon).size(::ui::IconSize::Sm).color(colors.muted_foreground))
                .child(label)
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    if enabled {
                        action(this, window, cx);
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
                    .bg(colors.surface)
                    .border_1()
                    .border_color(colors.border)
                    .shadow_lg()
                    // press-outside: a right-click menu, no trigger to toggle.
                    .close_on_press_outside(
                        "pdf-menu",
                        cx.listener(|this, _, _, cx| {
                            this.menu = None;
                            cx.notify();
                        }),
                    )
                    .when(web, |menu| {
                        menu.child(item("pdf-menu-copy-text", "copy", "Copy".into(), has, cx, |this, _, cx| {
                            let text = this.selected_text();
                            if !text.is_empty() {
                                super::copy_text(text, cx);
                            }
                        }))
                    })
                    .when(!web, |menu| {
                        // Add to chat (⌘L): the selection, or the PDF, as chips in the current chat.
                        menu.child(item(
                            "pdf-menu-chat",
                            "message-square-plus",
                            format!("{} to {}", if has { "Add selection" } else { "Add PDF" }, crate::host::chat_target(cx)).into(),
                            true,
                            cx,
                            |this, window, cx| {
                                window.focus(&this.focus_handle.clone(), cx);
                                window.dispatch_action(Box::new(crate::host::AddToChat), cx);
                            },
                        ))
                        .child(item("pdf-menu-copy-text", "copy", "Copy".into(), has, cx, |this, window, cx| {
                            this.on_copy(&super::Copy, window, cx)
                        }))
                        .child(item(
                            "pdf-menu-copy",
                            "quote",
                            "Copy quote with link".into(),
                            has || self.area.is_some(),
                            cx,
                            |this, _, cx| {
                                let passages = this.passages.clone();
                                this.capture(&passages, cx)
                            },
                        ))
                        .child(item("pdf-menu-link", "link", link_label, true, cx, |this, _, cx| this.copy_link(false, cx)))
                        .when(self.highlights_note().is_some(), |menu| {
                            menu.child(item("pdf-menu-note", "notebook-pen", "Open highlights note".into(), true, cx, |this, _, cx| {
                                this.open_highlights_note(cx)
                            }))
                        })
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
            let zoom = format!("{}%", (self.scale * 100.).round() as i64);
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
        if self.page_entry {
            self.page_entry = false;
            self.pending_page_input = true;
            self.focus(window, cx);
            cx.notify();
            return;
        }
        if self.editor.is_some() {
            self.close_editor(cx);
            return;
        }
        if self.bar {
            self.bar = false;
            self.set_selection(None, cx);
        }
        if self.search.open {
            self.close_search(window, cx);
        }
        self.clear_area(cx);
    }

    fn on_save_trace(&mut self, _: &super::SaveTrace, _: &mut Window, cx: &mut Context<Self>) {
        log::info!("pdf: ⌥⇧⌘Z: saving the zoom trace");
        self.save_trace(true, cx);
    }

    /// Saves the zoom trace (`super::trace`): asked for (⌥⇧⌘Z),
    /// to `zoom-<time>.jsonl` with a message; after every pinch, quietly, to
    /// `latest.jsonl` (the one before kept as `previous.jsonl`).
    pub fn save_trace(&mut self, asked: bool, cx: &mut Context<Self>) {
        let Some(dir) = crate::vaults::support_dir().map(|dir| dir.join("pdf-traces")) else {
            if asked {
                self.show_feedback("Couldn’t save the zoom trace: no support folder", cx);
            }
            return;
        };
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let file = if asked { dir.join(format!("zoom-{stamp}.jsonl")) } else { dir.join("latest.jsonl") };
        let header = serde_json::json!({ "kind": "pdf", "path": self.path, "dpr": self.dpr, "saved": stamp }).to_string();
        let text = format!("{header}\n{}", self.trace.lines());
        let task = cx.background_executor().spawn({
            let file = file.clone();
            async move {
                std::fs::create_dir_all(&dir)?;
                if !asked && file.is_file() {
                    let _ = std::fs::rename(&file, dir.join("previous.jsonl"));
                }
                std::fs::write(&file, text)
            }
        });
        cx.spawn(async move |this, cx| {
            let saved = task.await;
            let _ = this.update(cx, |this, cx| match saved {
                Ok(()) => {
                    log::info!("pdf: zoom trace saved to {}", file.display());
                    if asked {
                        this.show_feedback(&format!("Zoom trace saved: {}", file.display()), cx);
                    }
                }
                Err(error) => {
                    log::error!("pdf: zoom trace: {error}");
                    if asked {
                        this.show_feedback(&format!("Couldn’t save the zoom trace: {error}"), cx);
                    }
                }
            });
        })
        .detach();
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
            self.set_selection(
                Some((super::TextPos { page: first, item: 0, offset: 0 }, super::TextPos { page: last, item: end, offset: units })),
                cx,
            );
        }
    }

    // The scroll keys move smoothly (`app_core::key_scroll`).

    fn key_scroll_by(&mut self, dx: f64, dy: f64, window: &mut Window, cx: &mut Context<Self>) {
        app_core::key_scroll::scroll(self, point(px(dx as f32), px(dy as f32)), window, cx);
    }

    fn on_line_up(&mut self, _: &super::LineUp, window: &mut Window, cx: &mut Context<Self>) {
        self.key_scroll_by(0., -40., window, cx);
    }

    fn on_line_down(&mut self, _: &super::LineDown, window: &mut Window, cx: &mut Context<Self>) {
        self.key_scroll_by(0., 40., window, cx);
    }

    fn on_screen_up(&mut self, _: &super::ScreenUp, window: &mut Window, cx: &mut Context<Self>) {
        let step = (self.viewport.1 - 40.).max(40.);
        self.key_scroll_by(0., -step, window, cx);
    }

    fn on_screen_down(&mut self, _: &super::ScreenDown, window: &mut Window, cx: &mut Context<Self>) {
        let step = (self.viewport.1 - 40.).max(40.);
        self.key_scroll_by(0., step, window, cx);
    }

    fn on_left(&mut self, _: &super::ScrollLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.key_scroll_by(-40., 0., window, cx);
    }

    fn on_right(&mut self, _: &super::ScrollRight, window: &mut Window, cx: &mut Context<Self>) {
        self.key_scroll_by(40., 0., window, cx);
    }

    /// The reader's commands for Vim mode's `Space m` (docs/keymaps.md →
    /// Readers): dark mode, two pages, the sidebar, fit width and fit page,
    /// highlight the selection in the last colour, rotate.
    fn on_reader(&mut self, command: ReaderCommand, cx: &mut Context<Self>) {
        match command {
            ReaderCommand::Dark => self.set_dark(!self.prefs.dark, cx),
            ReaderCommand::DualPage => {
                let spread = if self.spread_mode == super::layout::SpreadMode::None {
                    super::layout::SpreadMode::Odd
                } else {
                    super::layout::SpreadMode::None
                };
                self.set_modes(self.scroll_mode, spread, cx);
            }
            ReaderCommand::Sidebar => self.toggle_sidebar(!self.prefs.sidebar, cx),
            ReaderCommand::FitWidth => self.set_zoom("page-width", cx),
            ReaderCommand::FitPage => self.set_zoom("page-fit", cx),
            ReaderCommand::Highlight => {
                let color = self.prefs.color.clone();
                self.highlight(&color, cx);
            }
            ReaderCommand::Rotate => self.rotate(cx),
        }
    }

    fn on_top(&mut self, _: &super::Top, _: &mut Window, cx: &mut Context<Self>) {
        // Vim's *N*`gg`: page N.
        if let Some(page) = crate::vim_layer::take_count(cx) {
            self.jump_to_page(page, cx);
            return;
        }
        self.key_scroll.stop();
        self.scroll_by(0., -self.scroll.1, cx);
    }

    fn on_bottom(&mut self, _: &super::Bottom, _: &mut Window, cx: &mut Context<Self>) {
        // zathura's *N*`G`: page N.
        if let Some(page) = crate::vim_layer::take_count(cx) {
            self.jump_to_page(page, cx);
            return;
        }
        let max = self.max_scroll().1;
        self.key_scroll.stop();
        self.scroll_by(0., max - self.scroll.1, cx);
    }
}

/// A reader command of `Space m`.
#[derive(Clone, Copy)]
enum ReaderCommand {
    Dark,
    DualPage,
    Sidebar,
    FitWidth,
    FitPage,
    Highlight,
    Rotate,
}

impl Render for PdfPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_fields(window, cx);
        let colors = *::ui::colors(cx);
        let sidebar = self.prefs.sidebar && self.is_ready();
        // At 560 px or narrower, the sidebar overlays the reader
        // (`@container pdf-pane (max-width: 560px)`).
        let pane_width = self.pane_width();
        let overlay = sidebar && pane_width <= 560.;
        self.sidebar_overlaid = overlay;
        let width = self.sidebar_live.unwrap_or(self.prefs.sidebar_width).min(if overlay {
            (pane_width - 24.).max(220.)
        } else {
            (pane_width * 0.65).max(220.)
        });
        let root = v_flex().key_context(super::CONTEXT);
        self.vim_listeners(root, cx)
            .on_action(cx.listener(Self::on_find))
            .on_action(cx.listener(Self::on_cancel))
            .on_action(cx.listener(Self::on_zoom_in))
            .on_action(cx.listener(Self::on_save_trace))
            .on_action(cx.listener(Self::on_zoom_out))
            .on_action(cx.listener(Self::on_zoom_reset))
            .on_action(cx.listener(|this, _: &super::ActualSize, _, cx| this.set_zoom("1", cx)))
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
            .on_action(cx.listener(Self::on_left))
            .on_action(cx.listener(Self::on_right))
            .on_action(cx.listener(|this, _: &super::ToggleDark, _, cx| this.on_reader(ReaderCommand::Dark, cx)))
            .on_action(cx.listener(|this, _: &super::ToggleDualPage, _, cx| this.on_reader(ReaderCommand::DualPage, cx)))
            .on_action(cx.listener(|this, _: &super::ToggleSidebar, _, cx| this.on_reader(ReaderCommand::Sidebar, cx)))
            .on_action(cx.listener(|this, _: &super::FitWidth, _, cx| this.on_reader(ReaderCommand::FitWidth, cx)))
            .on_action(cx.listener(|this, _: &super::FitPage, _, cx| this.on_reader(ReaderCommand::FitPage, cx)))
            .on_action(cx.listener(|this, _: &super::HighlightSelection, _, cx| this.on_reader(ReaderCommand::Highlight, cx)))
            .on_action(cx.listener(|this, _: &super::Rotate, _, cx| this.on_reader(ReaderCommand::Rotate, cx)))
            .size_full()
            .relative()
            .bg(colors.document)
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
                        let view = div()
                            .h_full()
                            .w(px(width as f32))
                            .flex_none()
                            .child(self.sidebar_view.clone().cached(StyleRefinement::default().size_full()));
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
                            .children(self.render_floating(cx))
                            .children(self.render_balloons(window, cx))
                            .children(self.render_message(cx))
                            .children(self.render_feedback(cx))
                            .children(self.render_vim(cx)),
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

impl app_core::key_scroll::KeyScrolled for PdfPane {
    fn key_scroll(&mut self) -> &mut app_core::key_scroll::KeyScroll {
        &mut self.key_scroll
    }

    fn scroll_view(&mut self, delta: Point<Pixels>, _: &mut Window, cx: &mut Context<Self>) -> Point<Pixels> {
        let before = self.scroll;
        self.scroll_by(f32::from(delta.x) as f64, f32::from(delta.y) as f64, cx);
        point(px((self.scroll.0 - before.0) as f32), px((self.scroll.1 - before.1) as f32))
    }
}
