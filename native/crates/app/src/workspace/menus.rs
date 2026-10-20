//! The pane, tab, tab-list and Workspace views menus (`PaneHost.tsx`'s
//! `PaneMenu`, `GroupActions` and `WorkspaceMenu`), in the compact layout of
//! October 3, 2026: everyday commands at the top level, moves and resizes in
//! submenus.
//!
//! Differences: the note's own items (View, Insert template, Save, Reveal,
//! Delete) stay in the note pane's ⋯ menu; the directional Swap pane and
//! Move pane rows are submenus of four items; List tabs has no per-row
//! close buttons (Close other tabs is there). Move ▸ To workspace lists the
//! vault's other workspaces (`spaces::move_to_workspace`).

use super::{KeepOpen, NewTab, PaneWorkspace, SplitDown, SplitRight, ToggleMaximize, CloseTab};
use crate::icons;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{prelude::FluentBuilder as _, *};
use pane_layout::geometry::Edge;

/// A menu item running `run` on the workspace.
fn item(
    workspace: &WeakEntity<PaneWorkspace>,
    label: impl Into<SharedString>,
    name: &str,
    run: impl Fn(&mut PaneWorkspace, &mut Window, &mut Context<PaneWorkspace>) + 'static,
) -> PopupMenuItem {
    let workspace = workspace.clone();
    PopupMenuItem::new(label).icon(icons::menu_icon(name)).on_click(move |_, window, cx| {
        let _ = workspace.update(cx, |this, cx| run(this, window, cx));
    })
}

pub fn pane_actions(workspace: WeakEntity<PaneWorkspace>, pane: String) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    move |menu, window, cx| build_pane_actions(workspace.clone(), &pane, menu, window, cx)
}

/// The Pane actions menu for a tab (the header's ⋯ and the tab's context
/// menu).
pub fn build_pane_actions(workspace: WeakEntity<PaneWorkspace>, pane: &str, menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let Some(this) = workspace.upgrade() else { return menu };
    let state = this.read(cx);
    let Some(group) = state.layout.group_of(pane).cloned() else { return menu };
    let preview = state.pane(pane).is_some_and(|p| p.is_preview());
    let maximized = state.is_maximized(&group.id);
    let index = group.views.iter().position(|v| v == pane).unwrap_or(0);
    let tabs = group.views.len();
    let others: Vec<(String, String)> = state
        .layout
        .groups()
        .iter()
        .filter(|g| g.id != group.id)
        .enumerate()
        .map(|(at, g)| (g.id.clone(), g.active_view.as_deref().map(|v| state.title(v).title.to_string()).unwrap_or_else(|| format!("pane {}", at + 1))))
        .collect();
    let swaps: Vec<(Edge, bool, bool)> = [Edge::Left, Edge::Top, Edge::Bottom, Edge::Right]
        .into_iter()
        .map(|side| (side, state.can_swap_pane(&group.id, side), state.can_move_pane(&group.id, side)))
        .collect();
    let (id, group_id) = (pane.to_owned(), group.id.clone());
    // Into another workspace's main pane (2026-10-03 in the Electron app).
    let elsewhere: Vec<pane_layout::workspaces::WorkspaceEntry> = state.workspaces().list.iter().filter(|e| e.id != state.workspaces().active).cloned().collect();
    let mut menu = menu.min_w(px(180.));
    if preview {
        let id = id.clone();
        menu = menu.item(item(&workspace, "Keep open", "pin", move |this, _, cx| this.keep(&id, cx)).action(Box::new(KeepOpen)));
    }
    let split = |edge: Edge, duplicate: bool| {
        let id = id.clone();
        move |this: &mut PaneWorkspace, window: &mut Window, cx: &mut Context<PaneWorkspace>| this.split(&id, edge, duplicate, window, cx)
    };
    menu = menu
        .item(item(&workspace, "Split right", "columns-2", split(Edge::Right, true)).action(Box::new(SplitRight)))
        .item(item(&workspace, "Split down", "rows-2", split(Edge::Bottom, true)).action(Box::new(SplitDown)))
        .item({
            let group = group_id.clone();
            item(&workspace, if maximized { "Restore panes" } else { "Maximize pane" }, if maximized { "minimize-2" } else { "maximize-2" }, move |this, window, cx| {
                this.toggle_maximize(&group, window, cx)
            })
            .action(Box::new(ToggleMaximize))
        });
    let moves = {
        let workspace = workspace.clone();
        let id = id.clone();
        let group_id = group_id.clone();
        move |menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>| {
            let reorder = |delta: isize| {
                let id = id.clone();
                move |this: &mut PaneWorkspace, window: &mut Window, cx: &mut Context<PaneWorkspace>| this.reorder(&id, delta, window, cx)
            };
            let split = |edge: Edge| {
                let id = id.clone();
                move |this: &mut PaneWorkspace, window: &mut Window, cx: &mut Context<PaneWorkspace>| this.split(&id, edge, false, window, cx)
            };
            let mut menu = menu
                .item(item(&workspace, "Tab left", "arrow-left", reorder(-1)).disabled(index == 0))
                .item(item(&workspace, "Tab right", "arrow-right", reorder(1)).disabled(index + 1 >= tabs))
                .item(item(&workspace, "To a new split right", "columns-2", split(Edge::Right)).disabled(tabs < 2))
                .item(item(&workspace, "To a new split below", "rows-2", split(Edge::Bottom)).disabled(tabs < 2));
            if !others.is_empty() {
                menu = menu.separator();
                for (target, title) in &others {
                    let (id, target) = (id.clone(), target.clone());
                    menu = menu.item(item(&workspace, format!("To {title}"), "panel-top", move |this, window, cx| this.move_to_group(&id, &target, window, cx)));
                }
            }
            if !elsewhere.is_empty() {
                let (workspace, id, elsewhere) = (workspace.clone(), id.clone(), elsewhere.clone());
                menu = menu.submenu_with_icon(Some(icons::menu_icon("layers")), "To workspace", window, cx, move |menu, _, cx| {
                    let text = crate::appearance::colors(cx)[note_model::palette::Var::Text];
                    let mut menu = menu.min_w(px(160.));
                    for entry in &elsewhere {
                        let (workspace, id, target) = (workspace.clone(), id.clone(), entry.id.clone());
                        let entry = entry.clone();
                        menu = menu.item(
                            PopupMenuItem::element(move |_, cx| {
                                gpui_kit::div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(super::ribbon::switcher::mark(&entry, 16., cx))
                                    .child(gpui_kit::div().text_color(text).child(entry.name.clone()))
                            })
                            .on_click(move |_, window, cx| {
                                let _ = workspace.update(cx, |this, cx| this.move_to_workspace(&id, &target, window, cx));
                            }),
                        );
                    }
                    menu
                });
            }
            let directions = |swap: bool| {
                let workspace = workspace.clone();
                let group_id = group_id.clone();
                let swaps = swaps.clone();
                move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
                    let mut menu = menu;
                    for (side, can_swap, can_move) in &swaps {
                        let (label, name) = match side {
                            Edge::Left => ("Left", "arrow-left"),
                            Edge::Top => ("Up", "arrow-up"),
                            Edge::Bottom => ("Down", "arrow-down"),
                            Edge::Right => ("Right", "arrow-right"),
                        };
                        let (group, side) = (group_id.clone(), *side);
                        menu = menu.item(
                            item(&workspace, label, name, move |this, window, cx| {
                                if swap {
                                    this.swap_pane(&group, side, window, cx)
                                } else {
                                    this.move_pane(&group, side, window, cx)
                                }
                            })
                            .disabled(if swap { !can_swap } else { !can_move }),
                        );
                    }
                    menu
                }
            };
            menu.separator()
                .submenu_with_icon(Some(icons::menu_icon("arrow-left-right")), "Swap pane", window, cx, directions(true))
                .submenu_with_icon(Some(icons::menu_icon("move")), "Move pane", window, cx, directions(false))
        }
    };
    let resizes = {
        let workspace = workspace.clone();
        let group_id = group_id.clone();
        move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
            let resize = |horizontal: bool, amount: f64| {
                let group = group_id.clone();
                move |this: &mut PaneWorkspace, window: &mut Window, cx: &mut Context<PaneWorkspace>| this.resize_pane(&group, horizontal, amount, window, cx)
            };
            menu.item(item(&workspace, "Wider", "move-horizontal", resize(true, 64.)))
                .item(item(&workspace, "Narrower", "fold-horizontal", resize(true, -64.)))
                .item(item(&workspace, "Taller", "move-vertical", resize(false, 64.)))
                .item(item(&workspace, "Shorter", "fold-vertical", resize(false, -64.)))
        }
    };
    let close = |right_only: Option<bool>| {
        let id = id.clone();
        move |this: &mut PaneWorkspace, window: &mut Window, cx: &mut Context<PaneWorkspace>| match right_only {
            None => this.close(&id, window, cx),
            Some(right_only) => this.close_tabs(&id, right_only, window, cx),
        }
    };
    menu.submenu_with_icon(Some(icons::menu_icon("move")), "Move", window, cx, moves)
        .submenu_with_icon(Some(icons::menu_icon("scaling")), "Resize", window, cx, resizes)
        .separator()
        .item(item(&workspace, "Close tab", "x", close(None)).action(Box::new(CloseTab)))
        .item(item(&workspace, "Close other tabs", "list-x", close(Some(false))).disabled(tabs < 2))
        .item(item(&workspace, "Close tabs to the right", "arrow-right-to-line", close(Some(true))).disabled(index + 1 >= tabs))
}

/// List tabs: every tab in a group, the active one checked, each with a
/// close button. The list stays open while tabs close from it (it is built
/// again in place), and ends with Close other tabs.
pub fn tab_list(workspace: WeakEntity<PaneWorkspace>, group: String) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    move |menu, window, cx| build_tab_list(workspace.clone(), group.clone(), menu, window, cx)
}

fn build_tab_list(workspace: WeakEntity<PaneWorkspace>, group: String, menu: PopupMenu, _: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let Some(this) = workspace.upgrade() else { return menu };
    let state = this.read(cx);
    let Some(g) = state.layout.group(&group).cloned() else { return menu };
    let rows: Vec<(String, String, String, bool)> = g
        .views
        .iter()
        .map(|id| {
            let kind = state.pane(id).map(|p| p.kind.clone()).unwrap_or_default();
            (id.clone(), state.title(id).title.to_string(), kind, g.active_view.as_deref() == Some(id))
        })
        .collect();
    let colors = crate::appearance::colors(cx);
    let (muted, text, hover) = (colors[note_model::palette::Var::Muted], colors[note_model::palette::Var::Text], colors[note_model::palette::Var::Hover]);
    let list = cx.entity().downgrade();
    let mut menu = menu.min_w(px(200.)).max_w(px(320.));
    for (id, title, kind, active) in &rows {
        let name = super::render::icon_name(kind);
        let (open, close) = (id.clone(), id.clone());
        let (title, active) = (title.clone(), *active);
        let (workspace_close, group_close, list) = (workspace.clone(), group.clone(), list.clone());
        let item = PopupMenuItem::element(move |_, _| {
            let (workspace, group, list, close) = (workspace_close.clone(), group_close.clone(), list.clone(), close.clone());
            gpui_kit::div()
                .flex()
                .items_center()
                .gap(px(8.))
                .w_full()
                .child(icons::icon(name, icons::NAV, muted))
                .child(gpui_kit::div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(text).child(title.clone()))
                .when(active, |this| this.child(icons::icon("check", icons::CLOSE, muted)))
                // `.pane-tab-menu-close`: closes this tab and keeps the list.
                .child(
                    gpui_kit::div()
                        .id(SharedString::from(format!("list-close-{close}")))
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(22.))
                        .rounded(px(4.))
                        .hover(|s| s.bg(hover))
                        .child(icons::icon("x", icons::CHIP, muted))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |event, window, cx| {
                            cx.stop_propagation();
                            if !event.standard_click() {
                                return;
                            }
                            let _ = workspace.update(cx, |this, cx| this.close(&close, window, cx));
                            let (workspace, group) = (workspace.clone(), group.clone());
                            let _ = list.update(cx, |menu, cx| {
                                menu.rebuild(window, cx, move |menu, window, cx| build_tab_list(workspace, group, menu, window, cx));
                            });
                        }),
                )
        })
        .on_click({
            let workspace = workspace.clone();
            move |_, window, cx| {
                let _ = workspace.update(cx, |this, cx| this.switch_to_tab(&open, true, window, cx));
            }
        });
        menu = menu.item(item);
    }
    if rows.len() > 1
        && let Some(active) = g.active_view.clone()
    {
        menu = menu.separator().item(item(&workspace, "Close other tabs", "list-x", move |this, window, cx| this.close_tabs(&active, false, window, cx)));
    }
    menu
}

/// A pane toggle's target menu (`PaneToggle.tsx`): each column and each
/// pane, with what it holds and whether it is hidden, then No pane.
pub fn toggle_targets(workspace: WeakEntity<PaneWorkspace>, slot: super::toggles::Slot, menu: PopupMenu, _: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    use pane_layout::toggle::{ToggleTarget, column_targets, same_toggle_target};
    let Some(this) = workspace.upgrade() else { return menu };
    let state = this.read(cx);
    let current = state.toggle_target(slot);
    let mut choices: Vec<(ToggleTarget, String)> = column_targets(&state.layout).into_iter().enumerate().map(|(i, t)| (t, format!("Column {}", i + 1))).collect();
    if let Some(ToggleTarget::Column(groups)) = &current
        && !choices.iter().any(|(t, _)| same_toggle_target(Some(t), current.as_ref()))
    {
        choices.push((ToggleTarget::Column(groups.clone()), format!("Column {}", choices.len() + 1)));
    }
    choices.extend(state.layout.groups().iter().enumerate().map(|(i, g)| (ToggleTarget::Group(g.id.clone()), format!("Pane {}", i + 1))));
    let rows: Vec<(ToggleTarget, String, bool)> = choices
        .into_iter()
        .map(|(target, label)| {
            let members = target.groups();
            let names: Vec<String> = members
                .iter()
                .filter_map(|g| state.layout.group(g))
                .map(|g| g.views.iter().map(|v| state.title(v).title.to_string()).collect::<Vec<_>>().join(", "))
                .collect();
            let shown = members.iter().filter(|g| state.is_group_visible(g)).count();
            let suffix = if shown == 0 { " · Hidden" } else if shown < members.len() { " · Partly hidden" } else { "" };
            let names = if names.is_empty() { "Empty pane".to_owned() } else { names.join(" + ") };
            let checked = same_toggle_target(current.as_ref(), Some(&target));
            (target, format!("{label}{suffix} — {names}"), checked)
        })
        .collect();
    let mut menu = menu.min_w(px(220.)).max_w(px(340.));
    for (target, label, checked) in rows {
        let workspace = workspace.clone();
        menu = menu.item(PopupMenuItem::new(label).checked(checked).on_click(move |_, _, cx| {
            let target = target.clone();
            let _ = workspace.update(cx, |this, cx| this.set_toggle_target(slot, Some(target), cx));
        }));
    }
    let none = workspace.clone();
    menu.separator().item(PopupMenuItem::new("No pane").checked(current.is_none()).on_click(move |_, _, cx| {
        let _ = none.update(cx, |this, cx| this.set_toggle_target(slot, None, cx));
    }))
}

/// The titlebar's Workspace views menu: reopen tools, a new tab, reset, and
/// the vault's Open vault, Reveal vault in Finder and New folder at vault root.
pub fn workspace_views(workspace: WeakEntity<PaneWorkspace>) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    move |menu, _, _| {
        menu.min_w(px(200.))
            .item(item(&workspace, "Files", "files", |this, window, cx| this.open_files(window, cx)))
            // `toolKinds`' order, as `openTool` opens them (Search takes focus).
            .item(item(&workspace, "Search", "search", |this, window, cx| {
                let state = crate::tools::patch("focus", serde_json::Value::from(1));
                this.open_tool("search", state, None, window, cx);
            }))
            .item(item(&workspace, "Bookmarks", "bookmark", |this, window, cx| {
                this.open_tool("bookmarks", Default::default(), None, window, cx);
            }))
            .item(item(&workspace, "Recent files", "rotate-ccw-clock", |this, window, cx| {
                this.open_tool("recent", Default::default(), None, window, cx);
            }))
            .item(item(&workspace, "Outline", "list-tree", |this, window, cx| {
                this.open_tool("outline", Default::default(), None, window, cx);
            }))
            .item(item(&workspace, "Calendar", "calendar-days", |this, window, cx| {
                this.open_tool("calendar", Default::default(), None, window, cx);
            }))
            .item(item(&workspace, "Recent notes", "clock-3", |this, window, cx| {
                this.open_tool("activity", Default::default(), None, window, cx);
            }))
            .item(item(&workspace, "References", "network", |this, window, cx| {
                this.open_tool("references", Default::default(), None, window, cx);
            }))
            .item(item(&workspace, "Vault graph", "waypoints", |this, window, cx| {
                this.open_tool("graph", Default::default(), None, window, cx);
            }))
            .separator()
            .item(item(&workspace, "New tab", "plus", |this, window, cx| this.new_tab(None, window, cx)).action(Box::new(NewTab)))
            .item(item(&workspace, "Reset pane arrangement", "layout-grid", |this, window, cx| this.reset_layout(window, cx)))
            .separator()
            // The vault's items (`WorkspaceMenu`; kept from the Files footer, 0.2.113).
            .item(item(&workspace, "Open vault", "folder-open", |this, window, cx| this.choose_vault(window, cx)))
            .item(item(&workspace, "Reveal vault in Finder", "folder-open", |this, _, cx| this.reveal_vault(cx)))
            .item(item(&workspace, "New folder at vault root", "folder-plus", |this, window, cx| this.new_folder_at_root(window, cx)))
            .separator()
            .item(PopupMenuItem::label(
                "⌥-drag a tab to move its whole pane. F6 moves between groups.",
            ))
    }
}

/// The tab strip's + on right-click: what a new tab opens, the Applets
/// launcher or the address bar (`browsing::settings::new_tab_opens_page`).
pub fn new_tab_choice(menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>) -> PopupMenu {
    let page = crate::browsing::settings::new_tab_opens_page();
    menu.min_w(px(200.))
        .item(PopupMenuItem::new("New tabs open Applets").checked(!page).on_click(|_, window, cx| {
            crate::browsing::settings::set_new_tab_opens_page(false);
            window.refresh();
            let _ = cx;
        }))
        .item(PopupMenuItem::new("New tabs open the address bar").checked(page).on_click(|_, window, cx| {
            crate::browsing::settings::set_new_tab_opens_page(true);
            window.refresh();
            let _ = cx;
        }))
        .separator()
        .item(PopupMenuItem::new("Home page and search settings…").on_click(|_, _, cx| crate::settings_dialog::open_at(crate::settings_dialog::Category::WebPages, cx)))
}
