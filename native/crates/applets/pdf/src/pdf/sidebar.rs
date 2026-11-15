//! The PDF sidebar (`PdfSidebar.tsx`, `PdfAnnotations.tsx`,
//! `PdfSidebarResize.tsx`): lazily drawn page thumbnails, the document
//! outline, and the linked annotations browser, with its resizable edge.
//! A cached view of its own: it redraws when its content changes, not when
//! the reader scrolls.

use super::links::{self, Grouping, Scope};
use super::render::PreviewKey;
use super::{PdfPane, SidebarMode};
use ::ui::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// A drag of the sidebar's edge.
#[derive(Clone, Copy)]
struct Resize {
    pointer: f32,
    initial: f64,
}

pub struct PdfSidebar {
    pane: WeakEntity<PdfPane>,
    thumbnails: ListState,
    count: usize,
    search: Entity<InputState>,
    query: String,
    scope: Scope,
    grouping: Grouping,
    limit: usize,
    resize: Option<Resize>,
    handle_focus: FocusHandle,
    _subscription: Subscription,
}

impl PdfSidebar {
    pub fn new(pane: WeakEntity<PdfPane>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search notes and excerpts…"));
        let subscription = cx.subscribe(&search, |this, input, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                this.query = input.read(cx).value().to_string();
                this.limit = 50;
                cx.notify();
            }
        });
        PdfSidebar {
            pane,
            thumbnails: ListState::new(0, ListAlignment::Top, px(400.)),
            count: 0,
            search,
            query: String::new(),
            scope: Scope::All,
            grouping: Grouping::Page,
            limit: 50,
            resize: None,
            handle_focus: cx.focus_handle(),
            _subscription: subscription,
        }
    }

    fn tab(
        &self,
        id: &'static str,
        icon: &'static str,
        label: &'static str,
        pressed: bool,
        cx: &mut Context<Self>,
        mode: Option<SidebarMode>,
    ) -> impl IntoElement + use<> {
        let colors = *::ui::colors(cx);
        let pane = self.pane.clone();
        div()
            .id(id)
            .w(px(30.))
            .h(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(5.))
            .when(pressed, |this| this.bg(colors.accent_soft))
            .when(!pressed, |this| this.hover(|s| s.bg(colors.hover)))
            .tooltip(move |window, cx| ::ui::Tip::new(label).build(window, cx))
            .child(::ui::Icon::new(icon).color(if pressed { colors.accent } else { colors.muted_foreground }))
            .on_click(move |_, _, cx| {
                let _ = pane.update(cx, |pane, cx| match mode {
                    Some(mode) => pane.set_sidebar_mode(mode, cx),
                    None => pane.toggle_sidebar(false, cx),
                });
            })
    }

    fn render_thumbnails(&mut self, pane: &Entity<PdfPane>, cx: &mut Context<Self>) -> AnyElement {
        let count = pane.read(cx).page_count();
        if count != self.count {
            self.count = count;
            self.thumbnails.reset(count);
        }
        let weak = pane.downgrade();
        list(self.thumbnails.clone(), move |index, window, cx| {
            let Some(pane) = weak.upgrade() else { return div().into_any_element() };
            let colors = *::ui::colors(cx);
            let (image, size, current, ratio) = pane.update(cx, |pane, cx| {
                let width = (super::render::PREVIEW_WIDTH * window.scale_factor() as f64).round() as u32;
                let key = PreviewKey { page: index as u32, rotation: pane.rotation, dark: pane.prefs.dark, width };
                let found = pane.cache.preview(&key);
                if found.is_none() {
                    pane.want_thumbnail(index, cx);
                }
                let (w, h) = pane.doc.as_ref().and_then(|d| d.boxes.get(index)).map_or((612., 792.), |b| b.size(pane.rotation as i32));
                (found.as_ref().map(|f| f.0.clone()), found.map(|f| f.1), pane.page == index + 1, h / w)
            });
            let height = (super::render::PREVIEW_WIDTH * ratio) as f32;
            let _ = size;
            div()
                .pb(px(8.))
                .child(
                    v_flex()
                        .id(("pdf-thumbnail", index))
                        .w_full()
                        .items_center()
                        .gap(px(6.))
                        .p(px(8.))
                        .min_h(px(190.))
                        .rounded(px(5.))
                        .when(current, |this| this.bg(colors.accent_soft).text_color(colors.accent))
                        .when(!current, |this| this.hover(|s| s.bg(colors.hover)))
                        .child(match image {
                            Some(image) => {
                                img(ImageSource::Render(image)).w(px(super::render::PREVIEW_WIDTH as f32)).h(px(height)).into_any_element()
                            }
                            None => div().w(px(super::render::PREVIEW_WIDTH as f32)).h(px(height)).into_any_element(),
                        })
                        .child(div().text_size(px(12.)).child((index + 1).to_string()))
                        .on_click({
                            let pane = pane.downgrade();
                            move |_, _, cx| {
                                let _ = pane.update(cx, |pane, cx| pane.jump_to_page(index + 1, cx));
                            }
                        }),
                )
                .into_any_element()
        })
        .size_full()
        .into_any_element()
    }

    fn render_outline(&mut self, pane: &Entity<PdfPane>, cx: &mut Context<Self>) -> AnyElement {
        let colors = *::ui::colors(cx);
        let muted = colors.muted_foreground;
        let (outline, collapsed) = {
            let pane = pane.read(cx);
            (pane.outline.clone(), pane.collapsed.clone())
        };
        let content = match outline {
            None => div().text_size(px(12.)).text_color(muted).child("Loading outline…").into_any_element(),
            Some(Err(_)) => div().text_size(px(12.)).text_color(muted).child("Could not load the PDF outline.").into_any_element(),
            Some(Ok(items)) if items.is_empty() => {
                div().text_size(px(12.)).text_color(muted).child("No outline in this PDF.").into_any_element()
            }
            Some(Ok(items)) => {
                let mut rows = Vec::new();
                fn walk(
                    items: &[super::model::OutlineItem],
                    path: Vec<usize>,
                    depth: usize,
                    collapsed: &std::collections::HashSet<Vec<usize>>,
                    rows: &mut Vec<(Vec<usize>, usize, super::model::OutlineItem)>,
                ) {
                    for (index, item) in items.iter().enumerate() {
                        let mut here = path.clone();
                        here.push(index);
                        rows.push((here.clone(), depth, item.clone()));
                        if !item.items.is_empty() && !collapsed.contains(&here) {
                            walk(&item.items, here, depth + 1, collapsed, rows);
                        }
                    }
                }
                walk(&items, Vec::new(), 0, &collapsed, &mut rows);
                let text = colors.foreground;
                let hover = colors.hover;
                v_flex()
                    .children(rows.into_iter().enumerate().map(|(row, (path, depth, item))| {
                        let open = !collapsed.contains(&path);
                        let has_children = !item.items.is_empty();
                        let toggle_pane = pane.downgrade();
                        let go_pane = pane.downgrade();
                        let dest = item.dest.clone();
                        h_flex()
                            .pl(px(10. * (depth as f32 + 1.)))
                            .items_start()
                            .gap(px(2.))
                            .child(div().id(("pdf-outline-toggle", row)).w(px(12.)).flex_none().pt(px(5.)).when(has_children, |this| {
                                this.child(
                                    ::ui::Icon::new(if open { "chevron-down" } else { "chevron-right" }).size_px(px(10.)).color(muted),
                                )
                                .on_click(move |_, _, cx| {
                                    let path = path.clone();
                                    let _ = toggle_pane.update(cx, |pane, cx| {
                                        if !pane.collapsed.remove(&path) {
                                            pane.collapsed.insert(path);
                                        }
                                        pane.sidebar_view.update(cx, |_, cx| cx.notify());
                                    });
                                })
                            }))
                            .child(
                                div()
                                    .id(("pdf-outline", row))
                                    .flex_1()
                                    .min_w_0()
                                    .px(px(4.))
                                    .py(px(3.))
                                    .rounded(px(4.))
                                    .text_size(px(12.))
                                    .text_color(text)
                                    .when(item.bold, |this| this.font_weight(FontWeight::BOLD))
                                    .when(item.italic, |this| this.italic())
                                    .when(dest.is_none(), |this| this.opacity(0.5))
                                    .when(dest.is_some(), |this| this.hover(|s| s.bg(hover)))
                                    .child(item.title.clone())
                                    .on_click(move |_, _, cx| {
                                        if let Some(dest) = &dest {
                                            let dest = dest.clone();
                                            let _ = go_pane.update(cx, |pane, cx| pane.go_to_destination(&dest, cx));
                                        }
                                    }),
                            )
                    }))
                    .into_any_element()
            }
        };
        div().id("pdf-outline-scroll").size_full().overflow_y_scroll().p(px(8.)).child(content).into_any_element()
    }

    fn render_annotations(&mut self, pane: &Entity<PdfPane>, cx: &mut Context<Self>) -> AnyElement {
        let colors = *::ui::colors(cx);
        let (annotations, current) = {
            let pane = pane.read(cx);
            (pane.annotations.clone(), pane.page as u32)
        };
        let filtered = links::browse(&annotations, &self.query, self.scope, current, &[], self.grouping);
        let notes = filtered.iter().map(|a| &a.path).collect::<std::collections::HashSet<_>>().len();
        let shown: Vec<&links::Annotation> = filtered.iter().take(self.limit).copied().collect();
        let groups = links::groups(&shown, self.grouping);
        let (muted, text, accent, border) = (colors.muted_foreground, colors.foreground, colors.accent, colors.border);
        let weak = pane.downgrade();
        let heading = v_flex()
            .px(px(14.))
            .pt(px(16.))
            .pb(px(10.))
            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(text).mb(px(4.)).child("Linked annotations"))
            .child(div().text_size(px(12.)).text_color(muted).child(format!(
                "{} {} in {} {}",
                filtered.len(),
                if filtered.len() == 1 { "reference" } else { "references" },
                notes,
                if notes == 1 { "note" } else { "notes" }
            )))
            .when(!annotations.is_empty(), |this| {
                this.child(
                    div()
                        .mt(px(8.))
                        .text_size(px(12.))
                        .text_color(muted)
                        .child("Click a highlight on the page to recolour, copy or remove it."),
                )
            });
        let sidebar = cx.entity();
        let select = |id: &'static str, label: &'static str, value: String, items: Vec<(String, Box<dyn Fn(&mut PdfSidebar)>)>| {
            let sidebar = sidebar.clone();
            let items = std::rc::Rc::new(items);
            let selected = items.iter().position(|(label, _)| *label == value);
            let options: Vec<String> = items.iter().map(|(label, _)| label.clone()).collect();
            ::ui::Field::new(label).flex_1().min_w_0().control(
                ::ui::Select::new(id).options(options).selected(selected).xsmall().w_full().on_change(move |index: &usize, _, cx| {
                    let (index, items) = (*index, items.clone());
                    sidebar.update(cx, |sidebar, cx| {
                        (items[index].1)(sidebar);
                        sidebar.limit = 50;
                        cx.notify();
                    });
                }),
            )
        };
        let scope_label = Scope::ALL.iter().find(|(s, _)| *s == self.scope).map_or("All references", |(_, l)| l).to_owned();
        let scopes: Vec<(String, Box<dyn Fn(&mut PdfSidebar)>)> = Scope::ALL
            .iter()
            .map(|&(scope, label)| (label.to_owned(), Box::new(move |s: &mut PdfSidebar| s.scope = scope) as Box<dyn Fn(&mut PdfSidebar)>))
            .collect();
        let groupings: Vec<(String, Box<dyn Fn(&mut PdfSidebar)>)> = vec![
            ("Page".to_owned(), Box::new(|s: &mut PdfSidebar| s.grouping = Grouping::Page)),
            ("Source note".to_owned(), Box::new(|s: &mut PdfSidebar| s.grouping = Grouping::Note)),
        ];
        let grouping_label = if self.grouping == Grouping::Page { "Page" } else { "Source note" }.to_owned();
        let controls = v_flex()
            .px(px(14.))
            .pb(px(12.))
            .border_b_1()
            .border_color(border)
            .child(::ui::TextField::new(&self.search).leading_icon("search").small().cleanable())
            .child(h_flex().gap(px(8.)).mt(px(10.)).child(select("pdf-annotation-scope", "Show", scope_label, scopes)).child(select(
                "pdf-annotation-group",
                "Group by",
                grouping_label,
                groupings,
            )));
        let results = if filtered.is_empty() {
            let empty = annotations.is_empty();
            v_flex()
                .py(px(24.))
                .gap(px(6.))
                .child(::ui::Icon::new("file-text").size_px(px(22.)).color(muted))
                .child(div().mt(px(6.)).text_size(px(13.)).text_color(text).child(if empty {
                    "No linked annotations yet"
                } else {
                    "No matching annotations"
                }))
                .child(div().text_size(px(12.)).text_color(muted).child(if empty {
                    "Copy a PDF source link into a note, or select a passage and choose Annotate in note."
                } else {
                    "Try another search or show all references."
                }))
                .into_any_element()
        } else {
            let mut column = v_flex();
            for (group_index, (label, path, items)) in groups.into_iter().enumerate() {
                column = column.child(
                    v_flex()
                        .pt(px(14.))
                        .pb(px(8.))
                        .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(muted).child(label))
                        .when_some(path, |this, path| this.child(div().text_size(px(11.)).text_color(muted).mt(px(3.)).child(path))),
                );
                for (index, item) in items.into_iter().enumerate() {
                    let kind = links::annotation_kind(item);
                    let color = item.location.color.clone().unwrap_or_else(|| links::DEFAULT_COLOR.into());
                    let dot =
                        links::rgb(&color).map(|[r, g, b]| Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a: 1. });
                    let (show, open) = (weak.clone(), weak.clone());
                    let (location, note, position) = (item.location.clone(), item.path.clone(), item.position);
                    let id = group_index * 10_000 + index;
                    column = column.child(
                        v_flex()
                            .py(px(10.))
                            .pb(px(12.))
                            .border_b_1()
                            .border_color(border)
                            .child(
                                h_flex()
                                    .justify_between()
                                    .items_center()
                                    .mb(px(6.))
                                    .text_size(px(12.))
                                    .text_color(muted)
                                    .child(
                                        h_flex()
                                            .gap(px(6.))
                                            .items_center()
                                            .when(kind != "Page link", |this| {
                                                this.when_some(dot, |this, dot| this.child(div().size(px(8.)).rounded_full().bg(dot)))
                                            })
                                            .child(kind),
                                    )
                                    .child(
                                        h_flex()
                                            .id(("pdf-annotation-page", id))
                                            .gap(px(5.))
                                            .px(px(6.))
                                            .py(px(4.))
                                            .rounded(px(4.))
                                            .text_color(accent)
                                            .hover(|s| s.bg(colors.hover))
                                            .child(format!("Page {}", item.location.page))
                                            .child(::ui::Icon::new("arrow-up-right").size_px(px(13.)).color(accent))
                                            .on_click(move |_, _, cx| {
                                                let fragment = links::location_fragment(&location);
                                                let _ = show.update(cx, |pane, cx| {
                                                    pane.locate(&fragment, cx);
                                                    if pane.pane_width() <= 560. {
                                                        pane.toggle_sidebar(false, cx);
                                                    }
                                                });
                                            }),
                                    ),
                            )
                            .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(text).child(item.title.clone()))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(muted)
                                    .mt(px(3.))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(item.path.clone()),
                            )
                            .when(!item.context.is_empty(), |this| {
                                this.child(div().mt(px(8.)).text_size(px(11.)).text_color(muted).child(item.context.join(" › ")))
                            })
                            .child(div().my(px(8.)).text_size(px(12.)).line_height(relative(1.6)).text_color(text).child(
                                if item.preview.is_empty() {
                                    format!("{kind} on page {}", item.location.page)
                                } else {
                                    item.preview.clone()
                                },
                            ))
                            .child(
                                h_flex()
                                    .id(("pdf-annotation-open", id))
                                    .gap(px(5.))
                                    .px(px(6.))
                                    .py(px(4.))
                                    .ml(px(-6.))
                                    .rounded(px(4.))
                                    .text_size(px(12.))
                                    .text_color(accent)
                                    .hover(|s| s.bg(colors.hover))
                                    .child(::ui::Icon::new("file-text").size_px(px(13.)).color(accent))
                                    .child("Open source note")
                                    .child(::ui::Icon::new("arrow-up-right").size_px(px(13.)).color(accent))
                                    .on_click(move |_, _, cx| {
                                        let note = note.clone();
                                        let _ = open.update(cx, |pane, cx| {
                                            let path = pane.vault.join(&note);
                                            cx.emit(super::PdfPaneEvent::OpenNote { path, offset: position });
                                        });
                                    }),
                            ),
                    );
                }
            }
            if filtered.len() > self.limit {
                let remaining = filtered.len() - self.limit;
                column = column.child(
                    ::ui::Button::new("pdf-more-annotations")
                        .label(format!("Show more annotations ({remaining} remaining)"))
                        .ghost()
                        .small()
                        .w_full()
                        .mt(px(12.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.limit += 50;
                            cx.notify();
                        })),
                );
            }
            column.into_any_element()
        };
        v_flex()
            .size_full()
            .text_size(px(12.))
            .child(heading)
            .child(controls)
            .child(div().id("pdf-annotation-results").flex_1().min_h_0().overflow_y_scroll().px(px(14.)).pb(px(14.)).child(results))
            .into_any_element()
    }

    fn render_resize(&self, pane: &Entity<PdfPane>, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = *::ui::colors(cx);
        let active = self.resize.is_some() || self.handle_focus.is_focused(window);
        let (soft, accent) = (colors.accent_soft, colors.accent);
        let weak = pane.downgrade();
        let sidebar = cx.entity().downgrade();
        div()
            .id("pdf-sidebar-resize")
            .track_focus(&self.handle_focus)
            .absolute()
            .top_0()
            .bottom_0()
            .right(px(-4.))
            .w(px(8.))
            .cursor(CursorStyle::ResizeLeftRight)
            .when(active, |this| this.bg(soft).border_x_1().border_color(accent))
            .hover(move |s| s.bg(soft).border_x_1().border_color(accent))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    let Some(pane) = this.pane.upgrade() else { return };
                    window.focus(&this.handle_focus, cx);
                    if event.click_count >= 2 {
                        this.resize = None;
                        pane.update(cx, |pane, cx| pane.set_sidebar_width(300., cx));
                        return;
                    }
                    let initial = pane.read(cx).prefs.sidebar_width;
                    this.resize = Some(Resize { pointer: f32::from(event.position.x), initial });
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                let Some(pane) = this.pane.upgrade() else { return };
                let width = pane.read(cx).prefs.sidebar_width;
                let max = pane.read(cx).sidebar_max();
                let next = match event.keystroke.key.as_str() {
                    "left" => Some((width - 20.).max(220.)),
                    "right" => Some((width + 20.).min(max)),
                    "home" => Some(220.),
                    "end" => Some(max),
                    "escape" if this.resize.is_some() => {
                        let initial = this.resize.take().map(|r| r.initial).unwrap_or(width);
                        pane.update(cx, |pane, cx| pane.preview_sidebar_width(None, initial, cx));
                        cx.stop_propagation();
                        None
                    }
                    _ => None,
                };
                if let Some(next) = next {
                    pane.update(cx, |pane, cx| pane.set_sidebar_width(next, cx));
                    cx.stop_propagation();
                }
            }))
            .child(
                canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        // Window-level listeners while dragging, so the pointer may
                        // leave the thin edge.
                        let (move_pane, move_sidebar) = (weak.clone(), sidebar.clone());
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                            if phase != DispatchPhase::Capture || event.pressed_button != Some(MouseButton::Left) {
                                return;
                            }
                            let Some(resize) = move_sidebar.upgrade().and_then(|s| s.read(cx).resize) else { return };
                            let _ = move_pane.update(cx, |pane, cx| {
                                let max = pane.sidebar_max();
                                let width =
                                    (resize.initial + (f32::from(event.position.x) - resize.pointer) as f64).clamp(220., max).round();
                                pane.preview_sidebar_width(Some(width), resize.initial, cx);
                            });
                        });
                        let (up_pane, up_sidebar) = (weak.clone(), sidebar.clone());
                        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                            if phase != DispatchPhase::Capture {
                                return;
                            }
                            let Some(entity) = up_sidebar.upgrade() else { return };
                            let Some(resize) = entity.update(cx, |s, cx| {
                                cx.notify();
                                s.resize.take()
                            }) else {
                                return;
                            };
                            let _ = up_pane.update(cx, |pane, cx| {
                                let width = pane.sidebar_live.unwrap_or(resize.initial);
                                pane.sidebar_live = None;
                                pane.set_sidebar_width(width, cx);
                            });
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}

impl Render for PdfSidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(pane) = self.pane.upgrade() else { return div().into_any_element() };
        let colors = *::ui::colors(cx);
        let mode = pane.read(cx).prefs.sidebar_mode;
        let content = match mode {
            SidebarMode::Thumbnails => div().size_full().p(px(8.)).child(self.render_thumbnails(&pane, cx)).into_any_element(),
            SidebarMode::Outline => self.render_outline(&pane, cx),
            SidebarMode::Annotations => self.render_annotations(&pane, cx),
        };
        v_flex()
            .relative()
            .size_full()
            .border_r_1()
            .border_color(colors.border)
            .bg(colors.surface_sunken)
            .child(
                h_flex()
                    .flex_none()
                    .gap(px(4.))
                    .p(px(8.))
                    .border_b_1()
                    .border_color(colors.border)
                    .child(self.tab(
                        "pdf-tab-thumbnails",
                        "panels-top-left",
                        "Page thumbnails",
                        mode == SidebarMode::Thumbnails,
                        cx,
                        Some(SidebarMode::Thumbnails),
                    ))
                    .child(self.tab(
                        "pdf-tab-outline",
                        "list",
                        "Table of contents",
                        mode == SidebarMode::Outline,
                        cx,
                        Some(SidebarMode::Outline),
                    ))
                    .child(self.tab(
                        "pdf-tab-annotations",
                        "messages-square",
                        "Linked annotations",
                        mode == SidebarMode::Annotations,
                        cx,
                        Some(SidebarMode::Annotations),
                    ))
                    .child(div().ml_auto().child(self.tab("pdf-sidebar-close", "x", "Close PDF sidebar", false, cx, None))),
            )
            .child(div().flex_1().min_h_0().child(content))
            .child(self.render_resize(&pane, window, cx))
            .into_any_element()
    }
}

impl PdfPane {
    /// `PdfSidebarResize`'s maximum: 600 px, 65% of the pane, or the pane
    /// less 24 px when narrow.
    pub fn sidebar_max(&self) -> f64 {
        let width = self.pane_width();
        (if width <= 560. { width - 24. } else { width * 0.65 }).clamp(220., 600.)
    }

    /// The pane's width, which the sidebar's overlay and maximum follow (the
    /// sidebar's parent in Electron). It is the pane's laid-out width, not
    /// the reading area plus the saved sidebar width: during a drag the
    /// sidebar is drawn at its live width (and a saved width over the
    /// maximum narrower), so that sum changed frame to frame, flipping the
    /// sidebar between overlaid and docked and the maximum between its two
    /// rules mid-drag. Before the first layout it is that sum.
    pub(super) fn pane_width(&self) -> f64 {
        let width = f64::from(f32::from(self.bounds.get().size.width));
        if width >= 1. {
            width
        } else {
            self.viewport.0 + if self.prefs.sidebar && !self.sidebar_overlaid { self.prefs.sidebar_width } else { 0. }
        }
    }

    /// A drag's live width (only the final one is saved).
    pub(super) fn preview_sidebar_width(&mut self, width: Option<f64>, _initial: f64, cx: &mut Context<Self>) {
        self.sidebar_live = width;
        cx.notify();
    }

    /// A thumbnail on screen wants its preview.
    pub(super) fn want_thumbnail(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.thumbnail_wanted.insert(index) {
            self.plan_key = None;
            let canvas = self.canvas.clone();
            cx.defer(move |cx| canvas.update(cx, |_, cx| cx.notify()));
        }
    }
}
