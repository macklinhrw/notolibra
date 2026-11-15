//! The toolbar (`.library-toolbar`) and what sits under it: the sidebar
//! toggle, the view's name and count, search, filters (⇧⌘F) with their
//! badge, sort, the four layouts (⌥1–⌥4), the thumbnail size, Add, undo,
//! redo and the inspector toggle; then the filter bar (`FilterBar`), "Show
//! subfolder content" in a folder with subfolders, and the trash's bar.

use super::{LibraryModel, LibraryView, ModelEvent};
use ::ui::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use library::controller::ViewPatch;
use library::layout::Layout;
use library::query::{ColorFilter, Filters, RatingFilter, Scope, Shape, Sort, SortKey, TagFilter, TagMode};
use note_model::palette::Var;

pub struct Toolbar {
    model: Entity<LibraryModel>,
    view: WeakEntity<LibraryView>,
    search: Option<Entity<ui::TextInput>>,
    tag_field: Option<Entity<ui::TextInput>>,
    width_field: Option<Entity<ui::TextInput>>,
    _model: Subscription,
}

/// Colours the colour filter offers (Eagle's picker narrowed to the folder
/// colours, grays and the light and dark ends).
const PRESETS: [&str; 16] = [
    "e5534b", "ec8a3b", "e2c044", "57ab5a", "39c5cf", "539bf5", "986ee2", "e275ad", "8b5a2b", "f0d9b5", "2d6a4f", "1e3a8a", "ffffff",
    "a0a0a0", "505050", "000000",
];

fn hex_color(hex: &str) -> Hsla {
    rgb(u32::from_str_radix(hex, 16).unwrap_or(0x808080)).into()
}

impl Toolbar {
    pub fn new(model: Entity<LibraryModel>, view: WeakEntity<LibraryView>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.subscribe(&model, |_, _, event: &ModelEvent, cx| {
            if matches!(event, ModelEvent::Data | ModelEvent::View) {
                cx.notify();
            }
        });
        Toolbar { model, view, search: None, tag_field: None, width_field: None, _model: subscription }
    }

    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(search) = &self.search {
            ui::focus_input(search, window, cx);
        }
    }

    /// The search text, for verification runs (it is the controller's).
    pub fn set_search(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(search) = &self.search {
            search.update(cx, |field, cx| field.set_text(text, window, cx));
        }
        if self.model.read(cx).controller.view.search != text {
            let text = text.to_owned();
            self.model.update(cx, |m, cx| m.apply(cx, |c| c.set_view(ViewPatch { search: Some(text), ..Default::default() })));
        }
    }

    fn set_filters(model: &Entity<LibraryModel>, change: impl FnOnce(&mut Filters), cx: &mut App) {
        model.update(cx, |m, cx| {
            let mut filters = m.controller.view.filters.clone();
            change(&mut filters);
            m.act(cx, |c| c.set_view(ViewPatch { filters: Some(filters), ..Default::default() }))
        });
    }

    fn fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.is_none() {
            let model = self.model.clone();
            let view = self.view.clone();
            let initial = self.model.read(cx).controller.view.search.clone();
            let field = cx.new(|cx| {
                let mut field = super::text_field("Search name, tags, notes, address…", &initial, 13., window, cx, move |text, _, cx| {
                    model.update(cx, |m, cx| m.act(cx, |c| c.set_view(ViewPatch { search: Some(text), ..Default::default() })));
                });
                field.on_key(move |key, window, cx| match key {
                    ui::InputKey::Escape | ui::InputKey::Enter { .. } | ui::InputKey::Down => {
                        if let Some(view) = view.upgrade() {
                            view.update(cx, |view, cx| {
                                if key == ui::InputKey::Escape {
                                    view.model.update(cx, |m, cx| {
                                        m.act(cx, |c| c.set_view(ViewPatch { search: Some(String::new()), ..Default::default() }))
                                    });
                                    view.toolbar.update(cx, |t, cx| t.set_search("", window, cx));
                                }
                                let focus = view.grid.read(cx).focus_handle().clone();
                                window.focus(&focus, cx);
                            });
                        }
                        true
                    }
                    _ => false,
                });
                field
            });
            self.search = Some(field);
        }
        if self.tag_field.is_none() {
            let model = self.model.clone();
            let field = cx.new(|cx| {
                let mut field = super::text_field("Add tag", "", 12., window, cx, |_, _, _| {});
                let model = model.clone();
                let this: WeakEntity<ui::TextInput> = cx.entity().downgrade();
                field.on_key(move |key, window, cx| {
                    let ui::InputKey::Enter { .. } = key else { return false };
                    let Some(field) = this.upgrade() else { return false };
                    let tag = field.read(cx).text(cx).trim().to_owned();
                    if tag.is_empty() {
                        return true;
                    }
                    Toolbar::set_filters(
                        &model,
                        |f| {
                            let mut current = f.tags.clone().unwrap_or(TagFilter { values: Vec::new(), mode: TagMode::Any });
                            if !current.values.contains(&tag) {
                                current.values.push(tag.clone());
                            }
                            f.tags = Some(current);
                        },
                        cx,
                    );
                    field.update(cx, |field, cx| field.set_text("", window, cx));
                    true
                });
                field
            });
            self.tag_field = Some(field);
        }
        if self.width_field.is_none() {
            let model = self.model.clone();
            let initial = self.model.read(cx).controller.view.filters.width.map(|(w, _)| w.to_string()).unwrap_or_default();
            let field = cx.new(|cx| {
                super::text_field("", &initial, 12., window, cx, move |text, _, cx| {
                    let value = text.trim().parse::<f64>().ok();
                    Toolbar::set_filters(&model, |f| f.width = value.map(|w| (w, f64::INFINITY)), cx);
                })
            });
            self.width_field = Some(field);
        }
    }
}

fn chip(id: impl Into<ElementId>, label: impl Into<SharedString>, pressed: bool, colors: &crate::appearance::Colors) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(22.))
        .px(px(8.))
        .rounded(px(11.))
        .flex()
        .items_center()
        .gap(px(4.))
        .text_size(px(12.))
        .whitespace_nowrap()
        .cursor_pointer()
        .bg(if pressed { colors[Var::Accent].opacity(0.3) } else { colors[Var::Hover] })
        .child(label.into())
}

fn toggle<T: PartialEq + Clone>(list: &[T], value: T) -> Vec<T> {
    if list.contains(&value) {
        list.iter().filter(|v| **v != value).cloned().collect()
    } else {
        list.iter().cloned().chain(std::iter::once(value)).collect()
    }
}

impl Toolbar {
    fn filter_bar(&self, colors: &crate::appearance::Colors, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (filters, kinds, now) = {
            let c = &self.model.read(cx).controller;
            (c.view.filters.clone(), c.kinds(), c.now())
        };
        let model = self.model.clone();
        let label = |text: &'static str| div().text_color(colors[Var::Muted]).child(text);
        let group = || h_flex().gap(px(5.)).text_size(px(12.));
        let colour = filters.colors.first().cloned();
        let m = model.clone();
        let colour_button = ::ui::Button::new("library-filter-colour")
            .leading(::ui::Icon::new("palette").when_some(colour.as_ref(), |icon, c| icon.color(hex_color(&c.hex))))
            .quiet()
            .small()
            .tooltip("Colour")
            .dropdown_menu(move |menu, _, _| {
                PRESETS.iter().fold(menu, |menu, hex| {
                    let m = m.clone();
                    let hex = hex.to_string();
                    menu.item(PopupMenuItem::new(format!("#{hex}")).on_click(move |_, _, cx| {
                        let hex = hex.clone();
                        Toolbar::set_filters(
                            &m,
                            |f| {
                                let tolerance = f.colors.first().map_or(20., |c| c.tolerance);
                                f.colors = vec![ColorFilter { hex, tolerance }];
                            },
                            cx,
                        )
                    }))
                })
            });
        let mut colour_group = group().child(label("Colour")).child(colour_button);
        if let Some(colour) = colour.clone() {
            let (m1, m2) = (model.clone(), model.clone());
            colour_group = colour_group
                .child(::ui::Slider::new("library-colour-tolerance", colour.tolerance as f32).range(5., 40.).step(1.).w(px(70.)).on_change(
                    move |value, _, cx| {
                        let tolerance = f64::from(*value).round();
                        Toolbar::set_filters(
                            &m1,
                            |f| {
                                if let Some(first) = f.colors.first_mut() {
                                    first.tolerance = tolerance;
                                }
                            },
                            cx,
                        )
                    },
                ))
                .child(
                    ::ui::Button::new("library-clear-colour")
                        .icon("x")
                        .quiet()
                        .xsmall()
                        .tooltip("Clear colour")
                        .on_click(move |_, _, cx| Toolbar::set_filters(&m2, |f| f.colors.clear(), cx)),
                );
        }
        let tag_mode = filters.tags.as_ref().map_or(TagMode::Any, |t| t.mode);
        let m = model.clone();
        let mode_button = div()
            .id("library-tag-mode")
            .px(px(6.))
            .h(px(22.))
            .rounded(px(5.))
            .border_1()
            .border_color(colors[Var::Border])
            .flex()
            .items_center()
            .cursor_pointer()
            .child(match tag_mode {
                TagMode::Any => "Any",
                TagMode::All => "All",
                TagMode::None => "None of",
            })
            .on_click(move |_, _, cx| {
                let next = match tag_mode {
                    TagMode::Any => TagMode::All,
                    TagMode::All => TagMode::None,
                    TagMode::None => TagMode::Any,
                };
                Toolbar::set_filters(
                    &m,
                    |f| f.tags = Some(TagFilter { values: f.tags.as_ref().map(|t| t.values.clone()).unwrap_or_default(), mode: next }),
                    cx,
                )
            });
        let mut tags_group = group().child(label("Tags")).child(mode_button);
        for (i, tag) in filters.tags.as_ref().map(|t| t.values.clone()).unwrap_or_default().into_iter().enumerate() {
            let m = model.clone();
            let remove = tag.clone();
            tags_group = tags_group.child(
                chip(("library-filter-tag", i), tag, false, colors)
                    .child(::ui::Icon::new("x").size_px(px(11.)).color(colors[Var::Muted]))
                    .on_click(move |_, _, cx| {
                        Toolbar::set_filters(
                            &m,
                            |f| {
                                if let Some(t) = &mut f.tags {
                                    t.values.retain(|v| *v != remove);
                                }
                            },
                            cx,
                        )
                    }),
            );
        }
        tags_group = tags_group.child(
            div().w(px(110.)).px(px(6.)).rounded(px(5.)).border_1().border_color(colors[Var::Border]).children(self.tag_field.clone()),
        );
        let mut rating_group = group().child(label("Rating"));
        let min = filters.rating.as_ref().map_or(0, |r| r.min);
        for rating in 1..=5u8 {
            let m = model.clone();
            rating_group = rating_group.child(
                div()
                    .id(("library-filter-star", rating as usize))
                    .cursor_pointer()
                    .child(::ui::Icon::new("star").size(::ui::IconSize::Sm).color(if min >= rating {
                        super::sidebar::folder_color(Some(library::model::FolderColor::Yellow), colors[Var::Muted])
                    } else {
                        colors[Var::Muted]
                    }))
                    .on_click(move |_, _, cx| {
                        Toolbar::set_filters(
                            &m,
                            |f| {
                                f.rating = if f.rating.as_ref().is_some_and(|r| r.min == rating) {
                                    None
                                } else {
                                    Some(RatingFilter { min: rating, exact: false })
                                }
                            },
                            cx,
                        )
                    }),
            );
        }
        let mut type_group = group().child(label("Type"));
        for (i, (kind, _)) in kinds.into_iter().enumerate() {
            let m = model.clone();
            let pressed = filters.kinds.iter().any(|k| k == kind.as_str());
            type_group = type_group.child(
                chip(("library-filter-kind", i), kind.label(), pressed, colors)
                    .on_click(move |_, _, cx| Toolbar::set_filters(&m, |f| f.kinds = toggle(&f.kinds, kind.as_str().to_owned()), cx)),
            );
        }
        let mut shape_group = group().child(label("Shape"));
        for (i, shape) in Shape::ALL.into_iter().enumerate() {
            let m = model.clone();
            let pressed = filters.shapes.contains(&shape);
            shape_group = shape_group.child(
                chip(("library-filter-shape", i), shape.label(), pressed, colors)
                    .on_click(move |_, _, cx| Toolbar::set_filters(&m, |f| f.shapes = toggle(&f.shapes, shape), cx)),
            );
        }
        let day = 86_400_000.;
        let added_days = filters.added.map(|(from, _)| ((now - from) / day).round() as i64);
        let m = model.clone();
        let added_label = match added_days {
            Some(1) => "Today",
            Some(7) => "Past week",
            Some(30) => "Past month",
            Some(365) => "Past year",
            _ => "Any time",
        };
        let added_button = div()
            .id("library-filter-added")
            .px(px(6.))
            .h(px(22.))
            .rounded(px(5.))
            .border_1()
            .border_color(colors[Var::Border])
            .flex()
            .items_center()
            .cursor_pointer()
            .child(added_label)
            .on_click(move |_, _, cx| {
                let next = match added_days {
                    None => Some(1.),
                    Some(1) => Some(7.),
                    Some(7) => Some(30.),
                    Some(30) => Some(365.),
                    _ => None,
                };
                Toolbar::set_filters(&m, |f| f.added = next.map(|days| (now - days * day, f64::INFINITY)), cx)
            });
        let added_group = group().child(label("Added")).child(added_button);
        let width_group = group().child(label("Min. width")).child(
            div().w(px(76.)).px(px(6.)).rounded(px(5.)).border_1().border_color(colors[Var::Border]).children(self.width_field.clone()),
        );
        let check = |id: &'static str, text: &'static str, on: bool, set: Box<dyn Fn(&mut Filters, bool)>| {
            let m = model.clone();
            h_flex()
                .id(id)
                .gap(px(6.))
                .text_size(px(12.))
                .cursor_pointer()
                .child(
                    div()
                        .size(px(13.))
                        .rounded(px(3.))
                        .border_1()
                        .border_color(if on { colors[Var::Accent] } else { colors[Var::Border] })
                        .bg(if on { colors[Var::Accent] } else { transparent_black() }),
                )
                .child(text)
                .on_click(move |_, _, cx| Toolbar::set_filters(&m, |f| set(f, !on), cx))
        };
        let active = filters.active();
        let m = model.clone();
        h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .gap_x(px(14.))
            .px(px(12.))
            .py(px(8.))
            .border_b_1()
            .border_color(colors[Var::Border])
            .bg(colors[Var::Pane])
            .child(colour_group)
            .child(tags_group)
            .child(rating_group)
            .child(type_group)
            .child(shape_group)
            .child(added_group)
            .child(width_group)
            .child(check(
                "library-filter-url",
                "Has address",
                filters.has_url == Some(true),
                Box::new(|f, on| f.has_url = on.then_some(true)),
            ))
            .child(check(
                "library-filter-note",
                "Has notes",
                filters.has_note == Some(true),
                Box::new(|f, on| f.has_note = on.then_some(true)),
            ))
            .when(active > 0, |d| {
                d.child(
                    div()
                        .id("library-filters-clear")
                        .ml_auto()
                        .text_size(px(12.))
                        .text_color(colors[Var::Accent])
                        .cursor_pointer()
                        .child("Clear all")
                        .on_click(move |_, _, cx| {
                            m.update(cx, |m, cx| {
                                m.act(cx, |c| c.set_view(ViewPatch { filters: Some(Filters::default()), ..Default::default() }))
                            })
                        }),
                )
            })
    }
}

impl Render for Toolbar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.fields(window, cx);
        let colors = crate::appearance::colors(cx).clone();
        let (scope_name, count, view, readonly, can_undo, can_redo, has_subfolders, trash) = {
            let m = self.model.read(cx);
            let c = &m.controller;
            let name = library::sidebar::scope_name(&c.view.scope, &c.data);
            let has_subfolders =
                matches!(&c.view.scope, Scope::Folder { id } if c.data.folders.iter().any(|f| f.parent.as_deref() == Some(id.as_str())));
            (name, 0usize, c.view.clone(), c.readonly, c.can_undo(), c.can_redo(), has_subfolders, 0usize)
        };
        let count = self.model.update(cx, |m, _| m.controller.visible().len()).max(count);
        let trash = if view.scope == Scope::Trash { self.model.update(cx, |m, _| m.controller.counts().trash) } else { trash };
        let model = self.model.clone();
        let button = |id: &'static str, icon: &'static str, tip: &str, pressed: bool| {
            let b = ::ui::Button::new(id).icon(icon).quiet().tooltip(tip.to_owned());
            if pressed { b.selected(true) } else { b }
        };
        let active_filters = view.filters.active();
        let m = model.clone();
        let sort = view.sort;
        let sort_button = div()
            .id("library-sort")
            .h(px(30.))
            .px(px(9.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .gap(px(5.))
            .text_color(colors[Var::Muted])
            .hover(|s| s.bg(colors[Var::Hover]).text_color(colors[Var::Text]))
            .cursor_pointer()
            .child(
                ::ui::Icon::new(if sort.descending { "arrow-down-wide-narrow" } else { "arrow-up-narrow-wide" })
                    .size_px(px(15.))
                    .color(colors[Var::Muted]),
            )
            .child(sort.key.label());
        let sort_menu =
            ::ui::Button::new("library-sort-menu").icon("chevron-down").quiet().small().tooltip("Sort").dropdown_menu(move |menu, _, _| {
                let mut menu = menu;
                for key in SortKey::ALL {
                    let m = m.clone();
                    menu = menu.item(PopupMenuItem::new(key.label()).checked(sort.key == key).on_click(move |_, _, cx| {
                        m.update(cx, |m, cx| {
                            m.act(cx, |c| c.set_view(ViewPatch { sort: Some(Sort { key, ..sort }), ..Default::default() }))
                        })
                    }));
                }
                menu = menu.separator();
                for (label, descending) in [("Ascending", false), ("Descending", true)] {
                    let m = m.clone();
                    menu = menu.item(PopupMenuItem::new(label).checked(sort.descending == descending).on_click(move |_, _, cx| {
                        m.update(cx, |m, cx| {
                            m.act(cx, |c| c.set_view(ViewPatch { sort: Some(Sort { descending, ..sort }), ..Default::default() }))
                        })
                    }));
                }
                menu
            });
        const LAYOUTS: [(Layout, &str, &str); 4] = [
            (Layout::Justified, "rectangle-horizontal", "⌥2"),
            (Layout::Masonry, "columns-3", "⌥3"),
            (Layout::Grid, "layout-grid", "⌥1"),
            (Layout::List, "layout-list", "⌥4"),
        ];
        let m = model.clone();
        let layouts = ::ui::Segmented::new("library-layout")
            .segments(LAYOUTS.map(|(layout, icon, keys)| ::ui::Segment::icon_only(icon, format!("{} ({keys})", layout.label()))))
            .selected(LAYOUTS.iter().position(|(layout, _, _)| *layout == view.layout).unwrap_or(0))
            .small()
            .on_change(move |index: &usize, _, cx| {
                let layout = LAYOUTS[*index].0;
                m.update(cx, |m, cx| m.act(cx, |c| c.set_view(ViewPatch { layout: Some(layout), ..Default::default() })))
            });
        let m = model.clone();
        // `@container (max-width: 760px)`: no size slider.
        let size_slider = (view.layout != Layout::List && !self.model.read(cx).narrow).then(|| {
            ::ui::Slider::new("library-thumbnail-size", view.size as f32).range(75., 600.).step(5.).w(px(96.)).on_change(
                move |value, _, cx| {
                    let size = f64::from(*value);
                    m.update(cx, |m, cx| m.act(cx, |c| c.set_view(ViewPatch { size: Some(size), ..Default::default() })));
                },
            )
        });
        let (m_add, v_add) = (model.clone(), self.view.clone());
        let add_menu = (!readonly).then(|| {
            button("library-add", "plus", "Add", false).dropdown_menu(move |menu, _, _| {
                let (m1, m2, v1) = (m_add.clone(), m_add.clone(), v_add.clone());
                menu.item(
                    PopupMenuItem::new("Add files…")
                        .icon(::ui::menu::icon("plus"))
                        .on_click(move |_, _, cx| m1.update(cx, |m, cx| m.choose_files(cx))),
                )
                .item(PopupMenuItem::new("Add from address…").icon(::ui::menu::icon("link-2")).on_click(move |_, window, cx| {
                    let _ = v1.update(cx, |v, cx| {
                        let dialog = super::dialogs::Dialog::url_in(window, cx);
                        v.open_dialog(dialog, cx);
                    });
                }))
                .separator()
                .item(
                    PopupMenuItem::new("Import Eagle library…")
                        .icon(::ui::menu::icon("images"))
                        .on_click(move |_, _, cx| m2.update(cx, |m, cx| m.choose_eagle(cx))),
                )
            })
        });
        let (m1, m2, m3, m4, m5) = (model.clone(), model.clone(), model.clone(), model.clone(), model.clone());
        let bar = h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .px(px(10.))
            .py(px(8.))
            .border_b_1()
            .border_color(colors[Var::Border])
            .child(
                button("library-sidebar-toggle", "panel-left", if view.show_sidebar { "Hide sidebar" } else { "Show sidebar" }, false)
                    .on_click(move |_, _, cx| {
                        m1.update(cx, |m, cx| {
                            let show = !m.controller.view.show_sidebar;
                            m.act(cx, |c| c.set_view(ViewPatch { show_sidebar: Some(show), ..Default::default() }))
                        })
                    }),
            )
            .child(
                h_flex()
                    .items_baseline()
                    .gap(px(8.))
                    .mx(px(6.))
                    .min_w_0()
                    .child(
                        div()
                            .max_w(px(220.))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(scope_name),
                    )
                    .child(div().text_size(px(12.)).text_color(colors[Var::Muted]).child(count.to_string())),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w(px(140.))
                    .h(px(30.))
                    .px(px(9.))
                    .gap(px(6.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(colors[Var::Border])
                    .bg(colors[Var::NoteSurface])
                    .child(::ui::Icon::new("search").size(::ui::IconSize::Sm).color(colors[Var::Muted]))
                    .children(self.search.clone()),
            )
            .child(
                div()
                    .relative()
                    .child(button("library-filters-toggle", "list-filter", "Filters (⇧⌘F)", view.show_filters).on_click(move |_, _, cx| {
                        m2.update(cx, |m, cx| {
                            let show = !m.controller.view.show_filters;
                            m.act(cx, |c| c.set_view(ViewPatch { show_filters: Some(show), ..Default::default() }))
                        })
                    }))
                    .when(active_filters > 0, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top(px(2.))
                                .right(px(2.))
                                .min_w(px(14.))
                                .h(px(14.))
                                .px(px(3.))
                                .rounded(px(7.))
                                .bg(colors[Var::Accent])
                                .text_color(colors[Var::AccentInk])
                                .text_size(px(9.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(active_filters.to_string()),
                        )
                    }),
            )
            .child(h_flex().child(sort_button).child(sort_menu))
            .child(layouts)
            .children(size_slider)
            .children(add_menu)
            .child(
                button("library-undo", "undo-2", "Undo (⌘Z)", false)
                    .disabled(!can_undo)
                    .on_click(move |_, _, cx| m3.update(cx, |m, cx| m.act(cx, |c| c.undo()))),
            )
            .child(
                button("library-redo", "redo-2", "Redo (⇧⌘Z)", false)
                    .disabled(!can_redo)
                    .on_click(move |_, _, cx| m4.update(cx, |m, cx| m.act(cx, |c| c.redo()))),
            )
            .child(
                button(
                    "library-inspector-toggle",
                    "panel-right",
                    if view.show_inspector { "Hide inspector" } else { "Show inspector" },
                    false,
                )
                .on_click(move |_, _, cx| {
                    m5.update(cx, |m, cx| {
                        let show = !m.controller.view.show_inspector;
                        m.act(cx, |c| c.set_view(ViewPatch { show_inspector: Some(show), ..Default::default() }))
                    })
                }),
            );
        let model = self.model.clone();
        let view_handle = self.view.clone();
        div()
            .w_full()
            .flex()
            .flex_col()
            .child(bar)
            .when(view.show_filters, |d| d.child(self.filter_bar(&colors, cx)))
            .when(has_subfolders, |d| {
                let on = view.with_subfolders;
                d.child(
                    h_flex()
                        .id("library-subfolders")
                        .gap(px(8.))
                        .px(px(14.))
                        .py(px(6.))
                        .text_size(px(12.))
                        .text_color(colors[Var::Muted])
                        .border_b_1()
                        .border_color(colors[Var::Border])
                        .cursor_pointer()
                        .child(
                            div()
                                .size(px(13.))
                                .rounded(px(3.))
                                .border_1()
                                .border_color(if on { colors[Var::Accent] } else { colors[Var::Border] })
                                .bg(if on { colors[Var::Accent] } else { transparent_black() }),
                        )
                        .child("Show subfolder content")
                        .on_click(move |_, _, cx| {
                            model.update(cx, |m, cx| {
                                m.act(cx, |c| c.set_view(ViewPatch { with_subfolders: Some(!on), ..Default::default() }))
                            })
                        }),
                )
            })
            .when(view.scope == Scope::Trash && trash > 0 && !readonly, |d| {
                d.child(
                    h_flex()
                        .gap(px(8.))
                        .px(px(14.))
                        .py(px(6.))
                        .text_size(px(12.))
                        .text_color(colors[Var::Muted])
                        .border_b_1()
                        .border_color(colors[Var::Border])
                        .child("Items in the trash keep their folders and tags until you delete them.")
                        .child(
                            div()
                                .id("library-empty-trash")
                                .ml_auto()
                                .px(px(10.))
                                .py(px(4.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(colors[Var::Border])
                                .text_color(colors[Var::Danger])
                                .cursor_pointer()
                                .child("Empty trash")
                                .on_click(move |_, _, cx| {
                                    let _ = view_handle
                                        .update(cx, |v, cx| v.open_dialog(super::dialogs::Dialog::ConfirmEmpty { ids: None }, cx));
                                }),
                        ),
                )
            })
    }
}
