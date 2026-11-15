//! The inspector (`Inspector` in `LibraryView.tsx`): with nothing selected,
//! the library (counts, where files go) or the folder being viewed (name,
//! description, colour); with a selection, its preview and palette (click a
//! colour to find similar ones), name, rating, tags with suggestions (T
//! focuses the field), folders, notes and source address, its information,
//! and its actions. Several items show only what they share, and edits apply
//! to all of them.

use super::{LibraryModel, LibraryView, ModelEvent};
use crate::images::GpuTextures;
use crate::images::thumbs::{Thumb, service};
use ::ui::menu::{DropdownMenu as _, PopupMenuItem};
use ::ui::{InputEvent, TextareaState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use library::controller::{FolderPatch, ItemPatch, ViewPatch};
use library::model::{FOLDER_COLORS, FolderColor, LibraryItem, item_path};
use library::query::{ColorFilter, Scope};
use std::sync::Arc;

struct ItemFields {
    id: String,
    name: Entity<ui::TextInput>,
    url: Entity<ui::TextInput>,
    note: Entity<TextareaState>,
    _subscriptions: Vec<Subscription>,
}

struct FolderFields {
    id: String,
    name: Entity<ui::TextInput>,
    description: Entity<ui::TextInput>,
    _subscriptions: Vec<Subscription>,
}

pub struct Inspector {
    model: Entity<LibraryModel>,
    view: WeakEntity<LibraryView>,
    item_fields: Option<ItemFields>,
    folder_fields: Option<FolderFields>,
    tag: Option<Entity<ui::TextInput>>,
    tag_text: String,
    owner: u64,
    _model: Subscription,
}

impl Inspector {
    pub fn new(model: Entity<LibraryModel>, view: WeakEntity<LibraryView>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.subscribe(&model, |_, _, event: &ModelEvent, cx| {
            if matches!(event, ModelEvent::Data | ModelEvent::Selection | ModelEvent::View) {
                cx.notify();
            }
        });
        let owner = GpuTextures::new_owner(cx);
        cx.on_release(|this: &mut Self, cx| GpuTextures::global(cx).release_owner(this.owner)).detach();
        Inspector { model, view, item_fields: None, folder_fields: None, tag: None, tag_text: String::new(), owner, _model: subscription }
    }

    /// T in the grid: the tag field.
    pub fn focus_tags(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tag) = &self.tag {
            ui::focus_input(tag, window, cx);
        }
    }

    fn add_tag(&mut self, tag: &str, window: &mut Window, cx: &mut Context<Self>) {
        let clean = tag.trim().trim_start_matches('#').to_owned();
        if !clean.is_empty() {
            let ids = self.model.read(cx).controller.view.selection.clone();
            self.model.update(cx, |m, cx| m.act(cx, |c| c.tag(&ids, &[clean], false)));
        }
        self.tag_text.clear();
        if let Some(field) = &self.tag {
            field.update(cx, |field, cx| field.set_text("", window, cx));
        }
        cx.notify();
    }

    /// Fields for the one selected item, made again when it changes.
    fn sync_fields(
        &mut self,
        one: Option<&Arc<LibraryItem>>,
        folder: Option<(String, String, Option<String>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match one {
            Some(item) if self.item_fields.as_ref().is_some_and(|f| f.id == item.id) => {}
            Some(item) => {
                let model = self.model.clone();
                let id = item.id.clone();
                let name = cx.new(|cx| super::text_field("Name", &item.name, 13., window, cx, |_, _, _| {}));
                let url = cx.new(|cx| super::text_field("https://…", item.url.as_deref().unwrap_or(""), 12., window, cx, |_, _, _| {}));
                let note = cx.new(|cx| TextareaState::new(window, cx));
                let text = item.note.clone().unwrap_or_default();
                note.update(cx, |state, cx| state.set_value(text, window, cx));
                let (m1, m2, m3, i1, i2, i3) = (model.clone(), model.clone(), model.clone(), id.clone(), id.clone(), id.clone());
                let blur = |state: &Entity<gpui_kit::component::input::InputState>| state.clone();
                let subscriptions = vec![
                    cx.subscribe(&blur(&name.read(cx).state), move |_, state, event: &InputEvent, cx| {
                        if let InputEvent::Blur | InputEvent::PressEnter { .. } = event {
                            let value = state.read(cx).value().trim().to_owned();
                            m1.update(cx, |m, cx| {
                                if !value.is_empty() && m.controller.item(&i1).is_some_and(|i| i.name != value) {
                                    m.act(cx, |c| {
                                        c.update_items(&[i1.clone()], &ItemPatch { name: Some(value), ..Default::default() }, "Rename")
                                    });
                                }
                            });
                        }
                    }),
                    cx.subscribe(&blur(&url.read(cx).state), move |_, state, event: &InputEvent, cx| {
                        if let InputEvent::Blur | InputEvent::PressEnter { .. } = event {
                            let value = state.read(cx).value().trim().to_owned();
                            m2.update(cx, |m, cx| {
                                let next = (!value.is_empty()).then_some(value);
                                if m.controller.item(&i2).is_some_and(|i| i.url != next) {
                                    m.act(cx, |c| {
                                        c.update_items(&[i2.clone()], &ItemPatch { url: Some(next), ..Default::default() }, "Address")
                                    });
                                }
                            });
                        }
                    }),
                    cx.subscribe(&note, move |_, state, event: &InputEvent, cx| {
                        if let InputEvent::Blur = event {
                            let value = state.read(cx).value().to_string();
                            m3.update(cx, |m, cx| {
                                let next = (!value.is_empty()).then_some(value);
                                if m.controller.item(&i3).is_some_and(|i| i.note != next) {
                                    m.act(cx, |c| {
                                        c.update_items(&[i3.clone()], &ItemPatch { note: Some(next), ..Default::default() }, "Notes")
                                    });
                                }
                            });
                        }
                    }),
                ];
                self.item_fields = Some(ItemFields { id, name, url, note, _subscriptions: subscriptions });
            }
            None => self.item_fields = None,
        }
        match folder {
            Some((id, _, _)) if self.folder_fields.as_ref().is_some_and(|f| f.id == id) => {}
            Some((id, name_text, description_text)) => {
                let model = self.model.clone();
                let name = cx.new(|cx| super::text_field("Folder name", &name_text, 13., window, cx, |_, _, _| {}));
                let description =
                    cx.new(|cx| super::text_field("Description", description_text.as_deref().unwrap_or(""), 12., window, cx, |_, _, _| {}));
                let (m1, m2, i1, i2) = (model.clone(), model.clone(), id.clone(), id.clone());
                let subscriptions = vec![
                    cx.subscribe(&name.read(cx).state.clone(), move |_, state, event: &InputEvent, cx| {
                        if let InputEvent::Blur | InputEvent::PressEnter { .. } = event {
                            let value = state.read(cx).value().trim().to_owned();
                            if !value.is_empty() {
                                m1.update(cx, |m, cx| {
                                    m.act(cx, |c| c.update_folder(&i1, &FolderPatch { name: Some(value), ..Default::default() }))
                                });
                            }
                        }
                    }),
                    cx.subscribe(&description.read(cx).state.clone(), move |_, state, event: &InputEvent, cx| {
                        if let InputEvent::Blur | InputEvent::PressEnter { .. } = event {
                            let value = state.read(cx).value().trim().to_owned();
                            m2.update(cx, |m, cx| {
                                m.act(cx, |c| {
                                    c.update_folder(
                                        &i2,
                                        &FolderPatch { description: Some((!value.is_empty()).then_some(value)), ..Default::default() },
                                    )
                                })
                            });
                        }
                    }),
                ];
                self.folder_fields = Some(FolderFields { id, name, description, _subscriptions: subscriptions });
            }
            None => self.folder_fields = None,
        }
        if self.tag.is_none() {
            let this = cx.entity().downgrade();
            let keys = this.clone();
            let field = cx.new(|cx| {
                let mut field = super::text_field("Add tag", "", 12., window, cx, move |text, _, cx| {
                    let _ = this.update(cx, |i, cx| {
                        i.tag_text = text;
                        cx.notify();
                    });
                });
                field.on_key(move |key, window, cx| match key {
                    ui::InputKey::Enter { .. } => keys
                        .update(cx, |i, cx| {
                            let text = i.tag_text.clone();
                            let suggestions = i.suggestions(cx);
                            let tag = suggestions.iter().find(|s| s.to_lowercase() == text.trim().to_lowercase()).cloned().unwrap_or(text);
                            i.add_tag(&tag, window, cx);
                        })
                        .is_ok(),
                    ui::InputKey::Escape => keys
                        .update(cx, |i, cx| {
                            if let Some(view) = i.view.upgrade() {
                                let focus = view.read(cx).grid.read(cx).focus_handle().clone();
                                window.focus(&focus, cx);
                            }
                        })
                        .is_ok(),
                    _ => false,
                });
                field
            });
            self.tag = Some(field);
        }
    }

    /// Known tags containing what is typed, not already on the selection (`suggestions`).
    fn suggestions(&self, cx: &mut Context<Self>) -> Vec<String> {
        let value = self.tag_text.trim().to_lowercase();
        if value.is_empty() {
            return Vec::new();
        }
        let shared = self.shared_tags(cx);
        self.model
            .update(cx, |m, _| m.controller.tags())
            .into_iter()
            .map(|(t, _)| t)
            .filter(|t| t.to_lowercase().contains(&value) && !shared.contains(t))
            .take(8)
            .collect()
    }

    fn shared_tags(&self, cx: &App) -> Vec<String> {
        let selected = self.model.read(cx).controller.selected();
        shared(selected.iter().map(|i| i.tags.clone()).collect())
    }
}

/// Values every list holds (`shared`).
fn shared(lists: Vec<Vec<String>>) -> Vec<String> {
    let mut iter = lists.into_iter();
    let Some(first) = iter.next() else { return Vec::new() };
    iter.fold(first, |common, list| common.into_iter().filter(|v| list.contains(v)).collect())
}

/// A thumbnail filling `height` (contained), drawn from the disk cache.
pub(super) fn preview(absolute: std::path::PathBuf, relative: String, height: f32, owner: u64) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let pixels = (f32::from(bounds.size.width).max(f32::from(bounds.size.height)) * window.scale_factor()) as u32;
            if let Thumb::Ready { texture, size, exact } = service().get(&absolute, &relative, pixels) {
                if !GpuTextures::global(cx).admit(&texture, owner) {
                    window.request_animation_frame();
                    return;
                }
                let (tw, th) = (size.0.max(1) as f32, size.1.max(1) as f32);
                let scale = (f32::from(bounds.size.width) / tw).min(f32::from(bounds.size.height) / th);
                let (w, h) = (tw * scale, th * scale);
                let image = Bounds {
                    origin: point(bounds.origin.x + (bounds.size.width - px(w)) / 2., bounds.origin.y + (bounds.size.height - px(h)) / 2.),
                    size: gpui_kit::size(px(w), px(h)),
                };
                let _ = window.paint_image(image, image, Corners::all(px(6.)), texture.0.clone(), 0, false);
                if !exact {
                    window.request_animation_frame();
                }
            } else {
                window.request_animation_frame();
            }
        },
    )
    .w_full()
    .h(px(height))
}

/// `.library-section h4`: 11 px, semibold, muted, upper case.
fn section(title: &'static str, colors: &::ui::Colors) -> Div {
    v_flex()
        .gap(px(6.))
        .pt(px(4.))
        .child(div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(colors.muted_foreground).child(title.to_uppercase()))
}

/// `.library-info div`: the term in an 80 px column, the value after it.
fn info_row(term: &str, value: impl IntoElement, colors: &::ui::Colors) -> Div {
    h_flex()
        .gap(px(8.))
        .text_size(px(12.))
        .child(div().w(px(80.)).flex_none().text_color(colors.muted_foreground).child(term.to_owned()))
        .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(value))
}

fn date(time: f64) -> String {
    if time == 0. {
        return "—".into();
    }
    chrono::DateTime::from_timestamp_millis(time as i64)
        .map(|d| d.with_timezone(&chrono::Local).format("%b %-d, %Y, %-I:%M %p").to_string())
        .unwrap_or_else(|| "—".into())
}

fn action_button(
    id: impl Into<ElementId>,
    icon: &'static str,
    label: &'static str,
    destructive: bool,
    colors: &::ui::Colors,
) -> Stateful<Div> {
    h_flex()
        .id(id)
        .gap(px(6.))
        .px(px(12.))
        .py(px(6.))
        .rounded(px(7.))
        .border_1()
        .border_color(colors.border)
        .bg(colors.surface)
        .text_size(px(12.))
        .when(destructive, |d| d.text_color(colors.danger))
        .hover(|s| s.bg(colors.hover))
        .cursor_pointer()
        .child(::ui::Icon::new(icon).size(::ui::IconSize::Sm).color(if destructive { colors.danger } else { colors.muted_foreground }))
        .child(label)
}

impl Render for Inspector {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = *::ui::colors(cx);
        let model = self.model.clone();
        let (selected, readonly, scope, files) = {
            let m = self.model.read(cx);
            (m.controller.selected(), m.controller.readonly, m.controller.view.scope.clone(), m.files.clone())
        };
        let folder = match &scope {
            Scope::Folder { id } if selected.is_empty() => {
                self.model.read(cx).controller.data.folder(id).map(|f| (f.id.clone(), f.name.clone(), f.description.clone(), f.color))
            }
            _ => None,
        };
        let one = (selected.len() == 1).then(|| selected[0].clone());
        self.sync_fields(
            one.as_ref(),
            folder.as_ref().map(|(id, name, description, _)| (id.clone(), name.clone(), description.clone())),
            window,
            cx,
        );
        let shell = div()
            .id("library-inspector")
            .w(px(280.))
            .h_full()
            .flex_shrink_0()
            .overflow_y_scroll()
            .p(px(12.))
            .border_l_1()
            .border_color(colors.border)
            .bg(colors.surface);
        if selected.is_empty() {
            let body = if let (Some((id, _, _, color)), Some(fields)) = (folder, &self.folder_fields) {
                let mut swatches = h_flex().gap(px(4.)).flex_wrap();
                for (i, option) in std::iter::once(None).chain(FOLDER_COLORS.iter().copied().map(Some)).enumerate() {
                    let (m, id) = (model.clone(), id.clone());
                    swatches = swatches.child(
                        div()
                            .id(("library-folder-colour", i))
                            .size(px(22.))
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(color == option, |d| d.border_1().border_color(colors.accent))
                            .cursor_pointer()
                            .child(div().size(px(14.)).rounded_full().bg(super::sidebar::folder_color(option, colors.muted_foreground)))
                            .when(!readonly, |d| {
                                d.on_click(move |_, _, cx| {
                                    m.update(cx, |m, cx| {
                                        m.apply(cx, |c| c.update_folder(&id, &FolderPatch { color: Some(option), ..Default::default() }))
                                    })
                                })
                            }),
                    );
                }
                v_flex()
                    .gap(px(10.))
                    .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child("Folder"))
                    .child(::ui::TextField::input(&fields.name).small())
                    .child(::ui::TextField::input(&fields.description).small())
                    .child(swatches)
            } else {
                let counts = self.model.update(cx, |m, _| m.controller.counts());
                let folders = self.model.read(cx).controller.data.folders.len();
                v_flex()
                    .gap(px(10.))
                    .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child("Library"))
                    .child(
                        v_flex()
                            .gap(px(4.))
                            .child(info_row("Items", counts.all.to_string(), &colors))
                            .child(info_row("Folders", folders.to_string(), &colors))
                            .child(info_row("Tags", counts.tags.len().to_string(), &colors))
                            .child(info_row("In trash", counts.trash.to_string(), &colors))
                            .child(info_row("Files go to", files, &colors)),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(colors.muted_foreground)
                            .child("Select items to see and edit their details. 0–5 rate, T tags, Space preview, hold Z to magnify."),
                    )
            };
            return shell.child(body).into_any_element();
        }
        let ids: Vec<String> = selected.iter().map(|i| i.id.clone()).collect();
        let tags = shared(selected.iter().map(|i| i.tags.clone()).collect());
        let folders_shared = shared(selected.iter().map(|i| i.folders.clone()).collect());
        let rating = if selected.iter().all(|i| i.rating == selected[0].rating) { selected[0].rating.unwrap_or(0) as i32 } else { -1 };
        let vault = self.model.read(cx).location.vault.clone();
        let mut body = v_flex().gap(px(10.));
        // Preview and palette.
        body = match &one {
            Some(item) => {
                let (m, id) = (model.clone(), item.id.clone());
                body.child(
                    div()
                        .id("library-preview")
                        .rounded(px(8.))
                        .bg(colors.foreground.opacity(0.05))
                        .p(px(4.))
                        .child(preview(vault.join(item_path(&item.src)), item_path(&item.src), 200., self.owner))
                        .on_click(move |event: &ClickEvent, _, cx| {
                            if event.click_count() >= 2 {
                                m.update(cx, |m, cx| {
                                    m.act(cx, |c| c.set_view(ViewPatch { viewer: Some(Some(id.clone())), ..Default::default() }))
                                });
                            }
                        }),
                )
            }
            None => body.child(
                v_flex()
                    .gap(px(6.))
                    .items_center()
                    .child(h_flex().gap(px(4.)).children(selected.iter().take(3).map(|item| {
                        div().w(px(80.)).child(preview(vault.join(item_path(&item.src)), item_path(&item.src), 64., self.owner))
                    })))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(format!("{} selected", selected.len()))),
            ),
        };
        if let Some(palette) = one.as_ref().and_then(|i| i.palette.clone()).filter(|p| !p.is_empty()) {
            let mut row = h_flex().h(px(22.)).rounded(px(6.)).overflow_hidden();
            for (i, (hex, share)) in palette.into_iter().take(8).enumerate() {
                let m = model.clone();
                let target = hex.clone();
                row = row.child(
                    div()
                        .id(("library-palette", i))
                        .h_full()
                        .flex_grow(1.)
                        .flex_basis(px(share.max(4.) as f32))
                        .bg(rgb(u32::from_str_radix(&hex, 16).unwrap_or(0)))
                        .cursor_pointer()
                        .tooltip(move |window, cx| ::ui::Tip::new(format!("#{hex} · {share}% — find similar colours")).build(window, cx))
                        .on_click(move |_, _, cx| {
                            m.update(cx, |m, cx| {
                                let mut filters = m.controller.view.filters.clone();
                                filters.colors = vec![ColorFilter { hex: target.clone(), tolerance: 20. }];
                                m.act(cx, |c| {
                                    c.set_view(ViewPatch { show_filters: Some(true), filters: Some(filters), ..Default::default() })
                                })
                            })
                        }),
                );
            }
            body = body.child(row);
        }
        if let Some(fields) = &self.item_fields {
            body = body.child(::ui::TextField::input(&fields.name).small());
        }
        // Rating.
        let mut stars = h_flex().gap(px(2.));
        for value in 1..=5 {
            let (m, ids) = (model.clone(), ids.clone());
            let on = rating >= value;
            stars = stars.child(
                div()
                    .id(("library-rating", value as usize))
                    .cursor_pointer()
                    .text_size(px(18.))
                    .line_height(px(20.))
                    // Lucide's star is an outline; a set star is filled, as the CSS fills it.
                    .text_color(if on {
                        super::sidebar::folder_color(Some(FolderColor::Yellow), colors.muted_foreground)
                    } else {
                        colors.muted_foreground
                    })
                    .child(if on { "★" } else { "☆" })
                    .when(!readonly, |d| {
                        d.on_click(move |_, _, cx| {
                            m.update(cx, |m, cx| m.apply(cx, |c| c.rate(&ids, if rating == value { 0 } else { value as u8 })))
                        })
                    }),
            );
        }
        body = body.child(stars);
        // Tags.
        let mut chips = h_flex().flex_wrap().gap(px(4.));
        for (i, tag) in tags.iter().enumerate() {
            let (m, ids, tag_value) = (model.clone(), ids.clone(), tag.clone());
            chips = chips.child(
                h_flex()
                    .id(("library-tag-chip", i))
                    .h(px(22.))
                    .px(px(8.))
                    .gap(px(4.))
                    .rounded(px(11.))
                    .bg(colors.hover)
                    .text_size(px(12.))
                    .child(::ui::Icon::new("hash").size_px(px(11.)).color(colors.muted_foreground))
                    .child(tag.clone())
                    .when(!readonly, |d| {
                        d.child(
                            div()
                                .id(("library-tag-remove", i))
                                .cursor_pointer()
                                .child(::ui::Icon::new("x").size_px(px(11.)).color(colors.muted_foreground))
                                .on_click(move |_, _, cx| m.update(cx, |m, cx| m.apply(cx, |c| c.tag(&ids, &[tag_value.clone()], true)))),
                        )
                    }),
            );
        }
        let suggestions = self.suggestions(cx);
        let mut tag_section = section("Tags", &colors).child(chips);
        if !readonly {
            if let Some(tag) = &self.tag {
                tag_section = tag_section.child(::ui::TextField::input(tag).small().leading_icon("tags"));
            }
            if !suggestions.is_empty() {
                let mut list = v_flex().rounded(px(6.)).border_1().border_color(colors.border).bg(colors.surface);
                for (i, suggestion) in suggestions.into_iter().enumerate() {
                    let this = cx.entity().downgrade();
                    let tag = suggestion.clone();
                    list = list.child(
                        div()
                            .id(("library-suggestion", i))
                            .px(px(8.))
                            .py(px(4.))
                            .text_size(px(12.))
                            .hover(|s| s.bg(colors.hover))
                            .cursor_pointer()
                            .child(suggestion)
                            .on_click(move |_, window, cx| {
                                let _ = this.update(cx, |i, cx| i.add_tag(&tag, window, cx));
                            }),
                    );
                }
                tag_section = tag_section.child(list);
            }
        }
        body = body.child(tag_section);
        // Folders.
        let mut folder_chips = h_flex().flex_wrap().gap(px(4.));
        let data_folders: Vec<(String, String, Option<FolderColor>)> =
            self.model.read(cx).controller.data.folders.iter().map(|f| (f.id.clone(), f.name.clone(), f.color)).collect();
        for (i, id) in folders_shared.iter().enumerate() {
            let Some((_, name, color)) = data_folders.iter().find(|(f, _, _)| f == id).cloned() else { continue };
            let (m, ids, folder) = (model.clone(), ids.clone(), id.clone());
            folder_chips = folder_chips.child(
                h_flex()
                    .id(("library-folder-chip", i))
                    .h(px(22.))
                    .px(px(8.))
                    .gap(px(4.))
                    .rounded(px(11.))
                    .bg(colors.hover)
                    .text_size(px(12.))
                    .child(div().size(px(9.)).rounded_full().bg(super::sidebar::folder_color(color, colors.muted_foreground)))
                    .child(name)
                    .when(!readonly, |d| {
                        d.child(
                            div()
                                .id(("library-folder-remove", i))
                                .cursor_pointer()
                                .child(::ui::Icon::new("x").size_px(px(11.)).color(colors.muted_foreground))
                                .on_click(move |_, _, cx| m.update(cx, |m, cx| m.apply(cx, |c| c.unfile(&ids, &folder)))),
                        )
                    }),
            );
        }
        if !readonly && !data_folders.is_empty() {
            let (m, ids) = (model.clone(), ids.clone());
            let picker: Vec<(String, String, usize)> = library::sidebar::folder_picker(&self.model.read(cx).controller.data)
                .into_iter()
                .map(|(f, d)| (f.id.clone(), f.name.clone(), d))
                .collect();
            // `.library-chips select`: "Add to folder…".
            let trigger = ::ui::Button::new("library-add-to-folder")
                .label("Add to folder…")
                .icon("folder-plus")
                .trailing_icon("chevron-down")
                .outline()
                .xsmall();
            folder_chips = folder_chips.child(trigger.dropdown_menu(move |menu, _, _| {
                picker.iter().fold(menu, |menu, (id, name, depth)| {
                    let (m, ids, id) = (m.clone(), ids.clone(), id.clone());
                    menu.item(
                        PopupMenuItem::new(format!("{}{name}", "   ".repeat(*depth)))
                            .on_click(move |_, _, cx| m.update(cx, |m, cx| m.apply(cx, |c| c.file(&ids, &id, false, None)))),
                    )
                })
            }));
        }
        body = body.child(section("Folders", &colors).child(folder_chips));
        if let (Some(item), Some(fields)) = (&one, &self.item_fields) {
            body = body.child(section("Notes", &colors).child(::ui::TextArea::new(&fields.note).height(px(80.)).disabled(readonly)));
            let url = item.url.clone();
            body = body.child(section("Source address", &colors).child(
                h_flex().gap(px(4.)).child(::ui::TextField::input(&fields.url).small().leading_icon("link").flex_1()).children(url.map(
                    |url| {
                        ::ui::Button::new("library-open-url")
                            .icon("external-link")
                            .quiet()
                            .small()
                            .tooltip("Open address")
                            .on_click(move |_, _, cx| cx.open_url(&url))
                    },
                )),
            ));
            let path = item_path(&item.src);
            let view = self.view.clone();
            let reveal = path.clone();
            let mut info = section("Information", &colors);
            if let (Some(w), Some(h)) = (item.w, item.h) {
                info = info.child(info_row("Dimensions", format!("{w} × {h}"), &colors));
            }
            if let Some(duration) = item.duration {
                info = info.child(info_row("Duration", library::grid::format_duration(duration), &colors));
            }
            info = info
                .child(info_row("Size", library::grid::format_bytes(item.size), &colors))
                .child(info_row("Type", item.ext.to_uppercase(), &colors))
                .child(info_row("Added", date(item.added), &colors))
                .child(info_row("Modified", date(item.modified), &colors))
                .child(info_row(
                    "File",
                    div().id("library-file-link").text_color(colors.link).cursor_pointer().child(path.clone()).on_click(move |_, _, cx| {
                        let _ = view.update(cx, |v, cx| v.reveal(&reveal, cx));
                    }),
                    &colors,
                ));
            let (m, id, v, open_path, embed) = (model.clone(), item.id.clone(), self.view.clone(), path.clone(), format!("![[{path}]]"));
            let m2 = model.clone();
            info = info.child(
                h_flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(action_button("library-action-preview", "maximize-2", "Preview", false, &colors).on_click(move |_, _, cx| {
                        m.update(cx, |m, cx| m.act(cx, |c| c.set_view(ViewPatch { viewer: Some(Some(id.clone())), ..Default::default() })))
                    }))
                    .child(action_button("library-action-open", "external-link", "Open", false, &colors).on_click(move |_, _, cx| {
                        let _ = v.update(cx, |v, cx| v.follow(&open_path, cx));
                    }))
                    .child(action_button("library-action-embed", "copy", "Copy embed", false, &colors).on_click(move |_, _, cx| {
                        crate::app_clipboard::write_text(embed.clone(), cx);
                        m2.update(cx, |m, cx| m.toast("Copied embed", cx));
                    })),
            );
            body = body.child(info);
        }
        if !readonly {
            let all_trashed = selected.iter().all(|i| i.deleted.is_some());
            let (m, ids) = (model.clone(), ids.clone());
            body = body.child(if all_trashed {
                action_button("library-action-restore", "rotate-ccw", "Restore", false, &colors)
                    .on_click(move |_, _, cx| m.update(cx, |m, cx| m.apply(cx, |c| c.restore(&ids))))
            } else {
                action_button("library-action-trash", "trash", "Move to trash", true, &colors).on_click(move |_, _, cx| {
                    m.update(cx, |m, cx| {
                        m.act(cx, |c| c.trash(&ids));
                        m.toast(library::adding::trash_notice(ids.len()), cx);
                    })
                })
            });
        }
        shell.child(body).into_any_element()
    }
}
