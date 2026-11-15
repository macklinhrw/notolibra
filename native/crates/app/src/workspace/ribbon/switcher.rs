//! The ribbon's workspace switcher (`WorkspaceSwitcher.tsx`,
//! `workspaces.css`; docs/workspaces.md): the list of workspaces beside the
//! ribbon's Workspaces button, with the active one checked. Clicking a row
//! switches to it; each row has Move up, Move down and Edit (rename, change
//! the emoji, delete); New workspace asks for a name and an emoji, with 12
//! suggestions or any emoji typed. Hovering the button opens it (150 ms),
//! and it closes 250 ms after the pointer leaves both, unless a form is
//! open; a click on the button keeps it open, Escape or a press elsewhere
//! closes it. ↑ ↓ move between rows and Return switches, when it has focus.
//!
//! The button itself (the active workspace's emoji or initial) is drawn by
//! the ribbon (`super::Ribbon`).

use super::{PaneWorkspace, Ribbon};
use ::ui::{InputEvent, InputState};
use gpui_kit::{prelude::FluentBuilder as _, *};
use pane_layout::workspaces::{DEFAULT_ID, WorkspaceEntry};
use ui::prelude::*;

/// `suggestions` in `WorkspaceSwitcher.tsx`.
pub const SUGGESTIONS: [&str; 12] = ["🏠", "💼", "📚", "🧠", "✍️", "🧪", "💻", "🎯", "🌱", "🎨", "🏃", "🗂️"];

/// The open form: a new workspace, or an edit of one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Editing {
    New,
    Edit(String),
}

pub struct SwitcherPanel {
    workspace: WeakEntity<PaneWorkspace>,
    ribbon: WeakEntity<Ribbon>,
    focus: FocusHandle,
    pub editing: Option<Editing>,
    name: Entity<InputState>,
    emoji: Entity<InputState>,
    /// The emoji chosen or typed (`icon` in the form's state).
    icon: String,
    /// The row ↑ ↓ moved to.
    highlighted: Option<String>,
    /// Where it was drawn last (window coordinates), and each row, for checks.
    pub drawn: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    pub rows_drawn: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<String, Bounds<Pixels>>>>,
    /// Whether the pointer was last seen over the list.
    pointer_over: std::rc::Rc<std::cell::Cell<bool>>,
    _subscriptions: Vec<Subscription>,
}

/// What the form's name field holds, for its Create button.
fn has_name(state: &Entity<InputState>, cx: &App) -> bool {
    !state.read(cx).value().trim().is_empty()
}

impl SwitcherPanel {
    pub fn new(workspace: WeakEntity<PaneWorkspace>, ribbon: WeakEntity<Ribbon>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Workspace name"));
        let emoji = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("🙂");
            state.set_text_align(TextAlign::Center, cx);
            state
        });
        let mut subscriptions = vec![
            cx.subscribe_in(&name, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            }),
            // `[...value].slice(-4)`: the last four characters typed.
            cx.subscribe_in(&emoji, window, |this, state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let value = state.read(cx).value().to_string();
                    let chars: Vec<char> = value.chars().collect();
                    let kept: String = chars[chars.len().saturating_sub(4)..].iter().collect();
                    if kept != value {
                        state.update(cx, |state, cx| state.replace_all(kept.clone(), window, cx));
                    }
                    this.icon = kept;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                _ => {}
            }),
        ];
        if let Some(ws) = workspace.upgrade() {
            subscriptions.push(cx.observe(&ws, |_, _, cx| cx.notify()));
        }
        SwitcherPanel {
            workspace,
            ribbon,
            focus: cx.focus_handle(),
            editing: None,
            name,
            emoji,
            icon: String::new(),
            highlighted: None,
            drawn: Default::default(),
            rows_drawn: Default::default(),
            pointer_over: Default::default(),
            _subscriptions: subscriptions,
        }
    }

    fn entries(&self, cx: &App) -> (Vec<WorkspaceEntry>, String, bool) {
        match self.workspace.upgrade() {
            Some(ws) => {
                let ws = ws.read(cx).workspaces();
                (ws.list.clone(), ws.active.clone(), ws.can_create())
            }
            None => (Vec::new(), String::new(), false),
        }
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.ribbon.update(cx, |ribbon, cx| ribbon.close_switcher(window, cx));
    }

    /// A row's click: shows that workspace and closes the list.
    pub fn choose(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.close(window, cx);
        let id = id.to_owned();
        let _ = self.workspace.update(cx, |ws, cx| ws.switch_workspace(&id, window, cx));
    }

    /// Opens the form for a new workspace or an edit, its name focused.
    pub fn edit(&mut self, editing: Option<Editing>, window: &mut Window, cx: &mut Context<Self>) {
        let initial = match &editing {
            Some(Editing::Edit(id)) => self.entries(cx).0.into_iter().find(|e| &e.id == id).map(|e| (e.name, e.icon)).unwrap_or_default(),
            _ => Default::default(),
        };
        self.icon = initial.1.clone();
        self.name.update(cx, |state, cx| state.set_value(initial.0, window, cx));
        self.emoji.update(cx, |state, cx| state.set_value(initial.1, window, cx));
        let opened = editing.is_some();
        self.editing = editing;
        if opened {
            let handle = self.name.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// The form's text, for checks.
    pub fn set_form_for_test(&mut self, name: &str, icon: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |state, cx| state.set_value(name.to_owned(), window, cx));
        self.emoji.update(cx, |state, cx| state.set_value(icon.to_owned(), window, cx));
        self.icon = icon.to_owned();
        cx.notify();
    }

    /// A suggestion pressed: chosen, or cleared when it was the choice.
    pub fn suggest(&mut self, emoji: &str, window: &mut Window, cx: &mut Context<Self>) {
        let next = if self.icon == emoji { String::new() } else { emoji.to_owned() };
        self.emoji.update(cx, |state, cx| state.set_value(next.clone(), window, cx));
        self.icon = next;
        cx.notify();
    }

    /// Create or Save (Return in either field). Needs a name.
    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.clone() else { return };
        let name = self.name.read(cx).value().to_string();
        if name.trim().is_empty() {
            return;
        }
        let icon = self.icon.clone();
        match editing {
            Editing::New => {
                self.editing = None;
                self.close(window, cx);
                let _ = self.workspace.update(cx, |ws, cx| ws.create_workspace(&name, &icon, window, cx));
            }
            Editing::Edit(id) => {
                let _ = self.workspace.update(cx, |ws, cx| ws.update_workspace(&id, Some(&name), Some(&icon), cx));
                self.edit(None, window, cx);
            }
        }
    }

    /// Delete, from an edit's form.
    pub fn delete(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let id = id.to_owned();
        self.edit(None, window, cx);
        let _ = self.workspace.update(cx, |ws, cx| ws.delete_workspace(&id, window, cx));
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            cx.stop_propagation();
            if self.editing.is_some() {
                self.edit(None, window, cx);
            } else {
                self.close(window, cx);
            }
            return;
        }
        if self.editing.is_some() {
            return;
        }
        let (list, active, _) = self.entries(cx);
        let at = self.highlighted.as_ref().or(Some(&active)).and_then(|id| list.iter().position(|e| &e.id == id)).unwrap_or(0);
        match key {
            "down" | "up" if !list.is_empty() => {
                let next = if key == "down" { (at + 1).min(list.len() - 1) } else { at.saturating_sub(1) };
                self.highlighted = Some(list[next].id.clone());
                cx.stop_propagation();
                cx.notify();
            }
            "enter" | "space" => {
                if let Some(entry) = list.get(at) {
                    let id = entry.id.clone();
                    cx.stop_propagation();
                    self.choose(&id, window, cx);
                }
            }
            _ => {}
        }
    }

    /// Takes keyboard focus (opened by a click, not by hovering), on the
    /// current workspace's row.
    pub fn take_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.highlighted = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn form(&self, editing: &Editing, cx: &mut Context<Self>) -> Div {
        let c = *ui::colors(cx);
        let mut suggestions = div().grid().grid_cols(6).gap(px(2.));
        for emoji in SUGGESTIONS {
            suggestions = suggestions.child(
                Button::new(SharedString::from(format!("workspace-suggest-{emoji}")))
                    .ghost()
                    .small()
                    .selected(self.icon == emoji)
                    .w_full()
                    .text_size(px(15.))
                    .child(emoji)
                    .on_click(cx.listener(move |this, _, window, cx| this.suggest(emoji, window, cx))),
            );
        }
        let ready = has_name(&self.name, cx);
        let mut actions = div().flex().gap(px(6.)).justify_end().items_center();
        if let Editing::Edit(id) = editing
            && id != DEFAULT_ID
        {
            let id = id.clone();
            actions = actions.child(
                Button::new("workspace-delete")
                    .label("Delete")
                    .icon("trash")
                    .ghost()
                    .small()
                    .text_color(c.danger)
                    .mr_auto()
                    .on_click(cx.listener(move |this, _, window, cx| this.delete(&id, window, cx))),
            );
        }
        actions = actions
            .child(
                Button::new("workspace-cancel")
                    .label("Cancel")
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.edit(None, window, cx))),
            )
            .child(
                Button::new("workspace-save")
                    .label(if matches!(editing, Editing::New) { "Create" } else { "Save" })
                    .primary()
                    .small()
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
            );
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(6.))
            .rounded(ui::radius::MD)
            .bg(c.hover.opacity(0.6))
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .child(TextField::new(&self.emoji).small().w(px(44.)).flex_none().text_size(px(15.)))
                    .child(TextField::new(&self.name).small().flex_1().min_w_0()),
            )
            .child(suggestions)
            .child(actions)
    }
}

/// `.workspace-mark`: the emoji, or the initial on the accent tint.
pub fn mark(entry: &WorkspaceEntry, size: f32, cx: &App) -> Div {
    let c = ui::colors(cx);
    let emoji = !entry.icon.is_empty();
    div()
        .flex_none()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded(if size < 20. { ui::radius::SM } else { ui::radius::MD })
        .when(!emoji, |d| {
            d.bg(c.accent_soft).text_color(c.foreground).font_weight(FontWeight::SEMIBOLD).text_size(px(if size < 20. { 10. } else { 12. }))
        })
        .when(emoji, |d| d.text_size(px(if size < 20. { 13. } else { 16. })))
        .line_height(px(size))
        .child(entry.mark())
}

impl Focusable for SwitcherPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SwitcherPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        let (list, active, can_create) = self.entries(cx);
        let focused = self.focus.is_focused(window);
        let highlighted = self.highlighted.clone().or_else(|| focused.then(|| active.clone()));
        let heading =
            SectionHeader::new("Workspaces").overline().px(px(6.)).pt(px(4.)).pb(px(2.)).action(Kbd::new("⌃⌥Q")).action(Kbd::new("⌃⌥E"));
        let mut rows = div().flex().flex_col().gap(px(1.));
        let count = list.len();
        for (index, entry) in list.iter().enumerate() {
            if self.editing.as_ref() == Some(&Editing::Edit(entry.id.clone())) {
                rows = rows.child(self.form(&Editing::Edit(entry.id.clone()), cx));
                continue;
            }
            let is_active = entry.id == active;
            let keyboard = highlighted.as_deref() == Some(entry.id.as_str()) && focused;
            let action = |name: &'static str, label: &'static str, enabled: bool, id: &str| {
                Button::new(SharedString::from(format!("workspace-{label}-{id}"))).icon(name).quiet().xsmall().disabled(!enabled).tooltip(
                    match label {
                        "up" => "Move up",
                        "down" => "Move down",
                        _ => "Rename or change icon",
                    },
                )
            };
            let (up, down, edit) = (entry.id.clone(), entry.id.clone(), entry.id.clone());
            let choose = entry.id.clone();
            let mut item = ListItem::new(SharedString::from(format!("workspace-choose-{}", entry.id)), entry.name.clone())
                .prefix(mark(entry, 22., cx))
                .force_state(keyboard.then_some(Interaction::Hover))
                .hover_action(action("arrow-up", "up", index > 0, &entry.id).on_click(cx.listener(move |this, _, _, cx| {
                    let _ = this.workspace.update(cx, |ws, cx| ws.move_workspace(&up, -1, cx));
                })))
                .hover_action(action("arrow-down", "down", index + 1 < count, &entry.id).on_click(cx.listener(move |this, _, _, cx| {
                    let _ = this.workspace.update(cx, |ws, cx| ws.move_workspace(&down, 1, cx));
                })))
                .hover_action(
                    action("pencil", "edit", true, &entry.id)
                        .on_click(cx.listener(move |this, _, window, cx| this.edit(Some(Editing::Edit(edit.clone())), window, cx))),
                )
                .on_click(cx.listener(move |this, _, window, cx| this.choose(&choose, window, cx)));
            if is_active {
                item = item.trailing(Icon::new("check").size(IconSize::Sm).color(c.accent)).font_weight(FontWeight::SEMIBOLD);
            }
            rows = rows.child(div().id(SharedString::from(format!("workspace-row-{}", entry.id))).relative().child(item).child({
                let (rows, id) = (self.rows_drawn.clone(), entry.id.clone());
                canvas(
                    move |b, _, _| {
                        rows.borrow_mut().insert(id.clone(), b);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full()
            }));
        }
        let footer = if self.editing == Some(Editing::New) {
            self.form(&Editing::New, cx).into_any_element()
        } else {
            div()
                .mt(px(3.))
                .pt(px(3.))
                .border_t_1()
                .border_color(c.border)
                .child(
                    ListItem::new("workspace-new", if can_create { "New workspace" } else { "New workspace (30 at most)" })
                        .icon("plus")
                        .disabled(!can_create)
                        .text_color(c.muted_foreground)
                        .on_click(cx.listener(|this, _, window, cx| this.edit(Some(Editing::New), window, cx))),
                )
                .into_any_element()
        };
        div()
            .id("workspace-switcher")
            .key_context("WorkspaceSwitcher")
            .track_focus(&self.focus)
            .relative()
            .on_key_down(cx.listener(Self::key_down))
            .child(Panel::popover().w(px(280.)).gap(px(4.)).p(px(6.)).child(heading).child(rows).child(footer))
            // Hover is the pointer's position against the list's bounds, read
            // from every move, never a hit test. Hit tests followed paint
            // order, and twice something drew over the element listening:
            // first the panel itself (it blocks the pointer from what is
            // beneath it), then, with translucent popups, the panel's own
            // surface above the overlay (October 31, 2026). Either way the
            // list never knew the pointer had come over and closed 250 ms
            // after it left the button. Presses outside close it.
            .child({
                let drawn = self.drawn.clone();
                let (over, ribbon) = (self.pointer_over.clone(), self.ribbon.clone());
                div()
                    .id("workspace-switcher-pointer")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    // A press elsewhere closes it; the button's own press keeps or toggles it.
                    // press-outside: the ribbon button is excluded by its bounds and toggles it itself.
                    .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        let on_button = this
                            .ribbon
                            .upgrade()
                            .is_some_and(|r| r.read(cx).button_bounds("workspaces", cx).is_some_and(|b| b.contains(&event.position)));
                        if !on_button {
                            this.close(window, cx);
                        }
                    }))
                    .child(
                        canvas(
                            move |b, _, _| drawn.set(b),
                            move |bounds, _, window, _| {
                                let report = {
                                    let (over, ribbon) = (over.clone(), ribbon.clone());
                                    move |inside: bool, cx: &mut App| {
                                        if over.replace(inside) != inside {
                                            let _ = ribbon.update(cx, |ribbon, cx| ribbon.switcher_hovered(inside, cx));
                                        }
                                    }
                                };
                                let moved = report.clone();
                                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                                    if phase == DispatchPhase::Bubble {
                                        moved(bounds.contains(&event.position), cx);
                                    }
                                });
                                // The pointer can leave the window without a last move.
                                window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                                    if phase == DispatchPhase::Bubble {
                                        report(false, cx);
                                    }
                                });
                            },
                        )
                        .size_full(),
                    )
            })
    }
}
