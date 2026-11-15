//! The sidebar (`Sidebar` in `LibraryView.tsx`): the library's title, the
//! filter box for folders and tags, the views with their counts (⌘1–⌘6),
//! quick access, smart folders, the folder tree (colours, counts, collapse,
//! rename by double-click, drag a folder onto another to nest it, drop cards
//! on a folder to file them) and the tags by group, starred first.

use super::{LibraryModel, LibraryView, ModelEvent};
use ::ui::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use library::controller::FolderPatch;
use library::model::{FOLDER_COLORS, FolderColor, ShortcutKind};
use library::query::Scope;
use std::collections::HashSet;

/// `--library-red` and friends.
pub fn folder_color(color: Option<FolderColor>, muted: Hsla) -> Hsla {
    let hex = match color {
        Some(FolderColor::Red) => 0xe5534b,
        Some(FolderColor::Orange) => 0xec8a3b,
        Some(FolderColor::Yellow) => 0xe2c044,
        Some(FolderColor::Green) => 0x57ab5a,
        Some(FolderColor::Aqua) => 0x39c5cf,
        Some(FolderColor::Blue) => 0x539bf5,
        Some(FolderColor::Purple) => 0x986ee2,
        Some(FolderColor::Pink) => 0xe275ad,
        None => return muted,
    };
    rgb(hex).into()
}

/// A folder being dragged onto another (`application/x-notolibra-library-folder`).
#[derive(Clone)]
pub struct FolderDrag {
    id: String,
    name: SharedString,
}

impl Render for FolderDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = ::ui::colors(cx);
        div()
            .px(px(8.))
            .py(px(3.))
            .rounded(px(6.))
            .bg(colors.surface)
            .border_1()
            .border_color(colors.border)
            .text_size(px(12.))
            .child(self.name.clone())
    }
}

fn collapsed_file() -> Option<std::path::PathBuf> {
    crate::vaults::support_dir().map(|d| d.join("library-collapsed.json"))
}

pub struct Sidebar {
    model: Entity<LibraryModel>,
    view: WeakEntity<LibraryView>,
    filter: Option<Entity<ui::TextInput>>,
    filter_text: String,
    collapsed: HashSet<String>,
    renaming: Option<(String, Entity<ui::TextInput>)>,
    _model: Subscription,
}

impl Sidebar {
    pub fn new(model: Entity<LibraryModel>, view: WeakEntity<LibraryView>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.subscribe(&model, |this, _, event: &ModelEvent, cx| match event {
            ModelEvent::Data | ModelEvent::View => cx.notify(),
            // A drag over the sidebar lights the folder under it.
            ModelEvent::Status => {
                if this.model.read(cx).dragging.is_some() || this.model.read(cx).drop_over.is_some() {
                    cx.notify();
                }
            }
            _ => {}
        });
        let collapsed =
            collapsed_file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Sidebar { model, view, filter: None, filter_text: String::new(), collapsed, renaming: None, _model: subscription }
    }

    fn toggle(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.collapsed.remove(id) {
            self.collapsed.insert(id.to_owned());
        }
        if let (Some(file), Ok(text)) = (collapsed_file(), serde_json::to_string(&self.collapsed)) {
            let _ = std::fs::write(file, text);
        }
        cx.notify();
    }

    fn set_scope(&self, scope: Scope, cx: &mut App) {
        self.model.update(cx, |m, cx| m.act(cx, |c| c.set_view(super::scope_patch(scope))));
    }

    /// Starts renaming a folder in place (a double-click, Rename, a new folder).
    pub fn rename(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.model.read(cx).controller.data.folder(id).map(|f| f.name.clone()).unwrap_or_default();
        let this = cx.entity().downgrade();
        let folder = id.to_owned();
        let field = cx.new(|cx| {
            let mut field = super::text_field("Folder name", &name, 13., window, cx, |_, _, _| {});
            let this = this.clone();
            field.on_key(move |key, window, cx| match key {
                ui::InputKey::Enter { .. } => this.update(cx, |s, cx| s.finish_rename(true, window, cx)).is_ok(),
                ui::InputKey::Escape => this.update(cx, |s, cx| s.finish_rename(false, window, cx)).is_ok(),
                _ => false,
            });
            field
        });
        ui::focus_input(&field, window, cx);
        let _ = folder;
        self.renaming = Some((id.to_owned(), field));
        cx.notify();
    }

    fn finish_rename(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, field)) = self.renaming.take() else { return };
        let name = field.read(cx).text(cx).trim().to_owned();
        if save && !name.is_empty() {
            self.model.update(cx, |m, cx| m.act(cx, |c| c.update_folder(&id, &FolderPatch { name: Some(name), ..Default::default() })));
        }
        if let Some(view) = self.view.upgrade() {
            let focus = view.read(cx).grid.read(cx).focus_handle().clone();
            window.focus(&focus, cx);
        }
        cx.notify();
    }
}

fn row_base(id: impl Into<ElementId>, active: bool, colors: &::ui::Colors) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(28.))
        .w_full()
        .min_w_0()
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(6.))
        .text_size(px(13.))
        .cursor_pointer()
        .when(active, |d| d.bg(colors.tab_active).text_color(colors.tab_active_foreground))
        .when(!active, |d| d.hover(|s| s.bg(colors.list_hover).text_color(colors.list_hover_foreground)))
}

fn label(text: impl Into<SharedString>) -> Div {
    div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(text.into())
}

fn heading(text: &'static str, colors: &::ui::Colors) -> Div {
    h_flex()
        .justify_between()
        .mt(px(14.))
        .mb(px(4.))
        .mx(px(8.))
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(colors.muted_foreground)
        .child(text.to_uppercase())
}

/// Records a row's bounds each frame, where dragged cards can drop.
fn drop_target(model: Entity<LibraryModel>, folder: Option<String>) -> impl IntoElement {
    canvas(
        move |bounds, _, cx| {
            model.update(cx, |m, _| m.drop_targets.push((bounds, folder.clone())));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

fn folder_menu(
    menu: PopupMenu,
    model: Entity<LibraryModel>,
    sidebar: WeakEntity<Sidebar>,
    id: String,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(folder) = model.read(cx).controller.data.folder(&id).cloned() else { return menu };
    let quick = model.read(cx).controller.data.quick_access.iter().any(|e| e.kind == ShortcutKind::Folder && e.id == id);
    let (m1, m2, m3, m4) = (model.clone(), model.clone(), model.clone(), model.clone());
    let (i1, i2, i3, i4, i5) = (id.clone(), id.clone(), id.clone(), id.clone(), id.clone());
    let s = sidebar.clone();
    let mut menu = menu
        .item(PopupMenuItem::new("Rename").on_click(move |_, window, cx| {
            let _ = s.update(cx, |s, cx| s.rename(&i1, window, cx));
        }))
        .item(PopupMenuItem::new("New subfolder").icon(::ui::menu::icon("folder-plus")).on_click(move |_, _, cx| {
            m1.update(cx, |m, cx| {
                m.act(cx, |c| c.create_folder("New folder", Some(&i2)));
            })
        }))
        .submenu("Colour", window, cx, move |menu, _, _| {
            std::iter::once(None).chain(FOLDER_COLORS.iter().copied().map(Some)).fold(menu, |menu, color| {
                let (m, id) = (m2.clone(), i3.clone());
                let label = color.map_or("No colour", FolderColor::as_str);
                menu.item(PopupMenuItem::new(label).checked(folder.color == color).on_click(move |_, _, cx| {
                    m.update(cx, |m, cx| m.apply(cx, |c| c.update_folder(&id, &FolderPatch { color: Some(color), ..Default::default() })))
                }))
            })
        })
        .item(
            PopupMenuItem::new(if quick { "Remove from quick access" } else { "Add to quick access" })
                .icon(::ui::menu::icon("star"))
                .on_click(move |_, _, cx| m3.update(cx, |m, cx| m.apply(cx, |c| c.toggle_quick_access(ShortcutKind::Folder, &i4)))),
        );
    if folder.parent.is_some() {
        let (m, id) = (model.clone(), id.clone());
        menu = menu.item(
            PopupMenuItem::new("Move to top level")
                .on_click(move |_, _, cx| m.update(cx, |m, cx| m.apply(cx, |c| c.move_folder(&id, None, None)))),
        );
    }
    menu.separator().item(
        PopupMenuItem::new("Delete folder (items stay)")
            .icon(::ui::menu::icon("trash"))
            .on_click(move |_, _, cx| m4.update(cx, |m, cx| m.apply(cx, |c| c.delete_folder(&i5)))),
    )
}

fn smart_menu(
    menu: PopupMenu,
    model: Entity<LibraryModel>,
    view: WeakEntity<LibraryView>,
    id: String,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let quick = model.read(cx).controller.data.quick_access.iter().any(|e| e.kind == ShortcutKind::Smart && e.id == id);
    let (v1, v2, m1, m2) = (view.clone(), view.clone(), model.clone(), model.clone());
    let (i1, i2, i3, i4) = (id.clone(), id.clone(), id.clone(), id.clone());
    menu.item(PopupMenuItem::new("Edit rules…").icon(::ui::menu::icon("funnel")).on_click(move |_, window, cx| {
        let _ = v1.update(cx, |v, cx| {
            let dialog = super::dialogs::Dialog::smart(v.model.clone(), Some(&i1), None, window, cx);
            v.open_dialog(dialog, cx);
        });
    }))
    .item(PopupMenuItem::new("New smart subfolder…").icon(::ui::menu::icon("plus")).on_click(move |_, window, cx| {
        let _ = v2.update(cx, |v, cx| {
            let dialog = super::dialogs::Dialog::smart(v.model.clone(), None, Some(&i2), window, cx);
            v.open_dialog(dialog, cx);
        });
    }))
    .item(
        PopupMenuItem::new(if quick { "Remove from quick access" } else { "Add to quick access" })
            .icon(::ui::menu::icon("star"))
            .on_click(move |_, _, cx| m1.update(cx, |m, cx| m.apply(cx, |c| c.toggle_quick_access(ShortcutKind::Smart, &i3)))),
    )
    .separator()
    .item(
        PopupMenuItem::new("Delete smart folder")
            .icon(::ui::menu::icon("trash"))
            .on_click(move |_, _, cx| m2.update(cx, |m, cx| m.apply(cx, |c| c.delete_smart_folder(&i4)))),
    )
}

fn tag_menu(
    menu: PopupMenu,
    model: Entity<LibraryModel>,
    view: WeakEntity<LibraryView>,
    tag: String,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let starred = model.read(cx).controller.data.starred_tags.contains(&tag);
    let (v, m1, m2, m3) = (view.clone(), model.clone(), model.clone(), model.clone());
    let (t1, t2, t3, t4) = (tag.clone(), tag.clone(), tag.clone(), tag.clone());
    menu.item(PopupMenuItem::new("Rename or merge…").icon(::ui::menu::icon("tag")).on_click(move |_, window, cx| {
        let _ = v.update(cx, |v, cx| {
            let dialog = super::dialogs::Dialog::rename_tag(&t1, window, cx);
            v.open_dialog(dialog, cx);
        });
    }))
    .item(
        PopupMenuItem::new(if starred { "Unstar" } else { "Star" })
            .icon(::ui::menu::icon("star"))
            .on_click(move |_, _, cx| m1.update(cx, |m, cx| m.apply(cx, |c| c.toggle_star(&t2)))),
    )
    .item(PopupMenuItem::new("Hide items with this tag").icon(::ui::menu::icon("x")).on_click(move |_, _, cx| {
        m2.update(cx, |m, cx| {
            let mut filters = m.controller.view.filters.clone();
            filters.tags = Some(library::query::TagFilter { values: vec![t3.clone()], mode: library::query::TagMode::None });
            m.act(cx, |c| {
                c.set_view(library::controller::ViewPatch { show_filters: Some(true), filters: Some(filters), ..Default::default() })
            })
        })
    }))
    .separator()
    .item(
        PopupMenuItem::new("Remove from all items")
            .icon(::ui::menu::icon("trash"))
            .on_click(move |_, _, cx| m3.update(cx, |m, cx| m.apply(cx, |c| c.delete_tag(&t4)))),
    )
}

impl Render for Sidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.filter.is_none() {
            let this = cx.entity().downgrade();
            let field = cx.new(|cx| {
                super::text_field("Find folders and tags", "", 12., window, cx, move |text, _, cx| {
                    let _ = this.update(cx, |s, cx| {
                        s.filter_text = text;
                        cx.notify();
                    });
                })
            });
            self.filter = Some(field);
        }
        let colors = *::ui::colors(cx);
        let model = self.model.clone();
        model.update(cx, |m, _| m.drop_targets.clear());
        let sidebar = cx.entity().downgrade();
        let view = self.view.clone();
        let (title, scope, readonly, quick, smart, folders, drop_over) = {
            let m = self.model.read(cx);
            let c = &m.controller;
            (
                m.location.title(),
                c.view.scope.clone(),
                c.readonly,
                library::sidebar::quick_access(&c.data).into_iter().map(|(s, n, col)| (s, n.to_owned(), col)).collect::<Vec<_>>(),
                library::sidebar::smart_rows(&c.data).into_iter().map(|(f, d)| (f.id.clone(), f.name.clone(), d)).collect::<Vec<_>>(),
                library::sidebar::folder_rows(&c.data, &self.collapsed, &self.filter_text.to_lowercase())
                    .into_iter()
                    .map(|r| {
                        (
                            r.folder.id.clone(),
                            r.folder.name.clone(),
                            r.folder.color,
                            r.folder.description.clone(),
                            r.depth,
                            r.has_children,
                            r.open,
                        )
                    })
                    .collect::<Vec<_>>(),
                m.drop_over.clone(),
            )
        };
        let counts = self.model.update(cx, |m, _| m.controller.counts());
        let tag_list = self.model.update(cx, |m, _| m.controller.tags());
        let (tag_groups, ungrouped) = {
            let data = &self.model.read(cx).controller.data;
            let (groups, rest) = library::sidebar::tag_sections(data, &tag_list, &self.filter_text);
            let groups: Vec<(String, Option<FolderColor>, Vec<(String, usize)>)> =
                groups.into_iter().map(|(g, members)| (g.name.clone(), g.color, members.into_iter().cloned().collect())).collect();
            (groups, rest.into_iter().cloned().collect::<Vec<_>>())
        };
        let starred: HashSet<String> = self.model.read(cx).controller.data.starred_tags.iter().cloned().collect();
        let entry = |scope_value: Scope,
                     name: &'static str,
                     icon: &'static str,
                     count: Option<usize>,
                     keys: &'static str,
                     cx: &mut Context<Self>| {
            let active = scope == scope_value;
            row_base(SharedString::from(format!("library-view-{name}")), active, &colors)
                .tooltip(move |window, cx| ::ui::Tip::new(format!("{name} ({keys})")).build(window, cx))
                .child(::ui::Icon::new(icon).size_px(px(15.)).color(colors.muted_foreground))
                .child(label(name))
                .children(count.map(|c| div().text_size(px(11.)).child(c.to_string())))
                .on_click(cx.listener(move |this, _, _, cx| this.set_scope(scope_value.clone(), cx)))
        };
        let mut list = v_flex().gap(px(1.));
        list = list
            .child(entry(Scope::All, "All", "images", Some(counts.all), "⌘1", cx))
            .child(entry(Scope::Uncategorized, "Uncategorized", "inbox", Some(counts.uncategorized), "⌘2", cx))
            .child(entry(Scope::Untagged, "Untagged", "tag", Some(counts.untagged), "⌘3", cx))
            .child(entry(Scope::Recent, "Recently added", "clock", None, "⌘4", cx))
            .child(entry(Scope::Random, "Random", "shuffle", None, "⌘5", cx))
            .child(entry(Scope::Trash, "Trash", "trash", Some(counts.trash), "⌘6", cx));
        if !quick.is_empty() {
            list = list.child(heading("Quick access", &colors));
            for (i, (target, name, color)) in quick.into_iter().enumerate() {
                let active = scope == target;
                let count = match &target {
                    Scope::Folder { id } => counts.folders.get(id).copied(),
                    _ => None,
                };
                let icon: AnyElement = match &target {
                    Scope::Folder { .. } => {
                        div().size(px(9.)).rounded_full().bg(folder_color(color, colors.muted_foreground)).into_any_element()
                    }
                    _ => ::ui::Icon::new("sparkles").size_px(px(15.)).color(colors.muted_foreground).into_any_element(),
                };
                list = list.child(
                    row_base(("library-quick", i), active, &colors)
                        .child(icon)
                        .child(label(name))
                        .children(count.map(|c| div().text_size(px(11.)).child(c.to_string())))
                        .on_click(cx.listener(move |this, _, _, cx| this.set_scope(target.clone(), cx))),
                );
            }
        }
        let new_smart = (!readonly).then(|| {
            let view = view.clone();
            ::ui::Button::new("library-new-smart").icon("plus").quiet().small().tooltip("New smart folder").on_click(
                move |_, window, cx| {
                    let _ = view.update(cx, |v, cx| {
                        let dialog = super::dialogs::Dialog::smart(v.model.clone(), None, None, window, cx);
                        v.open_dialog(dialog, cx);
                    });
                },
            )
        });
        list = list.child(heading("Smart folders", &colors).children(new_smart));
        for (id, name, depth) in smart {
            let active = scope == Scope::Smart { id: id.clone() };
            let (menu_model, menu_view, menu_id) = (model.clone(), view.clone(), id.clone());
            let target = Scope::Smart { id: id.clone() };
            list = list.child(
                div().pl(px(depth as f32 * 14. + 16.)).child(
                    row_base(SharedString::from(format!("library-smart-{id}")), active, &colors)
                        .child(::ui::Icon::new("sparkles").size_px(px(15.)).color(colors.muted_foreground))
                        .child(label(name))
                        .on_click(cx.listener(move |this, _, _, cx| this.set_scope(target.clone(), cx)))
                        .context_menu(move |menu, _, cx| smart_menu(menu, menu_model.clone(), menu_view.clone(), menu_id.clone(), cx)),
                ),
            );
        }
        let new_folder = (!readonly).then(|| {
            ::ui::Button::new("library-new-folder").icon("folder-plus").quiet().small().tooltip("New folder").on_click(cx.listener(
                |this, _, window, cx| {
                    let folder = this.model.update(cx, |m, cx| m.act(cx, |c| c.create_folder("New folder", None)));
                    this.rename(&folder.id, window, cx);
                },
            ))
        });
        list = list.child(heading("Folders", &colors).id("library-folders-root").children(new_folder).on_drop(cx.listener(
            |this, drag: &FolderDrag, _, cx| {
                let id = drag.id.clone();
                this.model.update(cx, |m, cx| m.act(cx, |c| c.move_folder(&id, None, None)));
            },
        )));
        for (id, name, color, description, depth, has_children, open) in folders {
            let active = scope == Scope::Folder { id: id.clone() };
            let over = drop_over.as_ref().is_some_and(|o| o.as_deref() == Some(id.as_str()));
            let count = counts.folders.get(&id).copied().unwrap_or(0);
            let renaming = self.renaming.as_ref().filter(|(r, _)| *r == id).map(|(_, f)| f.clone());
            let (menu_model, menu_sidebar, menu_id) = (model.clone(), sidebar.clone(), id.clone());
            let target = Scope::Folder { id: id.clone() };
            let (toggle_id, rename_id, drag, drop_id) =
                (id.clone(), id.clone(), FolderDrag { id: id.clone(), name: name.clone().into() }, id.clone());
            let twisty = div()
                .id(SharedString::from(format!("library-twisty-{id}")))
                .w(px(16.))
                .h(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .when(!has_children, |d| d.invisible())
                .child(
                    ::ui::Icon::new(if open { "chevron-down" } else { "chevron-right" })
                        .size(::ui::IconSize::Xs)
                        .color(colors.muted_foreground),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.toggle(&toggle_id, cx)));
            let body: AnyElement = match renaming {
                Some(field) => div().flex_1().px(px(6.)).child(field).into_any_element(),
                None => row_base(SharedString::from(format!("library-folder-{id}")), active, &colors)
                    .tooltip({
                        let text = description.filter(|d| !d.is_empty()).unwrap_or_else(|| name.clone());
                        move |window, cx| ::ui::Tip::new(text.clone()).build(window, cx)
                    })
                    .child(div().size(px(9.)).rounded_full().bg(folder_color(color, colors.muted_foreground)))
                    .child(label(name.clone()))
                    .child(div().text_size(px(11.)).child(count.to_string()))
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        if event.click_count() >= 2 && !this.model.read(cx).controller.readonly {
                            this.rename(&rename_id, window, cx);
                        } else {
                            this.set_scope(target.clone(), cx);
                        }
                    }))
                    .when(!readonly, |d| d.on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone())))
                    .on_drop(cx.listener(move |this, drag: &FolderDrag, _, cx| {
                        let (id, parent) = (drag.id.clone(), drop_id.clone());
                        this.model.update(cx, |m, cx| m.act(cx, |c| c.move_folder(&id, Some(&parent), None)));
                    }))
                    .drag_over::<FolderDrag>(|style, _, _, _| style.border_1())
                    .context_menu(move |menu, window, cx| {
                        folder_menu(menu, menu_model.clone(), menu_sidebar.clone(), menu_id.clone(), window, cx)
                    })
                    .into_any_element(),
            };
            list = list.child(
                h_flex()
                    .relative()
                    .rounded(px(6.))
                    .pl(px(depth as f32 * 14.))
                    .when(over, |d| d.bg(colors.accent.opacity(0.12)).border_1().border_color(colors.accent))
                    .child(twisty)
                    .child(body)
                    .child(drop_target(model.clone(), Some(id.clone()))),
            );
        }
        list = list.child(heading("Tags", &colors));
        let tag_row = |tag: String, count: usize, cx: &mut Context<Self>| {
            let active = scope == Scope::Tag { tag: tag.clone() };
            let star = starred.contains(&tag);
            let (menu_model, menu_view, menu_tag) = (model.clone(), view.clone(), tag.clone());
            let target = Scope::Tag { tag: tag.clone() };
            row_base(SharedString::from(format!("library-tag-{tag}")), active, &colors)
                .child(::ui::Icon::new(if star { "star" } else { "hash" }).size_px(px(15.)).color(if star {
                    folder_color(Some(FolderColor::Yellow), colors.muted_foreground)
                } else {
                    colors.muted_foreground
                }))
                .child(label(tag))
                .child(div().text_size(px(11.)).child(count.to_string()))
                .on_click(cx.listener(move |this, _, _, cx| this.set_scope(target.clone(), cx)))
                .context_menu(move |menu, _, cx| tag_menu(menu, menu_model.clone(), menu_view.clone(), menu_tag.clone(), cx))
        };
        let no_tags = tag_groups.is_empty() && ungrouped.is_empty();
        for (name, color, members) in tag_groups {
            list = list.child(
                div()
                    .mt(px(8.))
                    .mx(px(10.))
                    .mb(px(2.))
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(folder_color(color, colors.muted_foreground))
                    .child(name),
            );
            for (tag, count) in members {
                list = list.child(tag_row(tag, count, cx));
            }
        }
        for (tag, count) in ungrouped {
            list = list.child(tag_row(tag, count, cx));
        }
        if no_tags {
            list = list.child(div().mx(px(10.)).my(px(4.)).text_size(px(12.)).text_color(colors.muted_foreground).child("No tags yet"));
        }
        div()
            .id("library-sidebar")
            .w(px(232.))
            .h_full()
            .flex_shrink_0()
            .overflow_y_scroll()
            .px(px(8.))
            .pt(px(10.))
            .pb(px(24.))
            .border_r_1()
            .border_color(colors.border)
            .bg(colors.surface_sunken)
            .child(
                h_flex()
                    .gap(px(8.))
                    .px(px(8.))
                    .pt(px(4.))
                    .pb(px(8.))
                    .text_size(px(14.))
                    .child(::ui::Icon::new("images").size_px(px(15.)).color(colors.muted_foreground))
                    .child(label(title).font_weight(FontWeight::SEMIBOLD)),
            )
            .child(
                div()
                    .mx(px(2.))
                    .mb(px(8.))
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(colors.border)
                    .children(self.filter.clone()),
            )
            .child(list)
    }
}
